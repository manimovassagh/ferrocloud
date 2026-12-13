//! Running a function: waiting for its answer, as an event (run later,
//! with retries), or a dry run. Each run's lines go to CloudWatch Logs as
//! Lambda writes them (`START`, the code's lines, `END`, `REPORT`), and
//! its numbers to CloudWatch's `AWS/Lambda`.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use serde_json::{Value, json};

use super::{Ctx, Lambda, code, group};
use crate::clock;
use crate::functions::pool::{Outcome, Pool, Ran, Request, Setup};
use crate::json_input::Input;
use crate::metrics::Datum;
use crate::protocol::{Fault, Reply};
use crate::service::Call;
use crate::store::Store;

/// The biggest payload a request may have that waits for its answer, and
/// one that's an event.
const MAX_SYNC: usize = 6 * 1024 * 1024;
const MAX_EVENT: usize = 256 * 1024;
/// How many environments a function without reserved concurrency may
/// have at once, here.
const LOCAL_CONCURRENCY: usize = 10;

/// An event, to run later.
#[derive(Debug, Clone)]
pub struct Later {
    pub region: String,
    pub name: String,
    pub qualifier: Option<String>,
    pub payload: Bytes,
    pub request_id: String,
    /// Which try this is: 0 for the first.
    pub attempt: u32,
    /// When it was sent, ms since 1970.
    pub sent: u64,
}

/// The function a request runs, at the version it runs.
pub struct Target {
    pub region: String,
    pub name: String,
    pub version: String,
    /// The settings of that version.
    pub config: Value,
    /// `$LATEST`'s, which hold what isn't versioned (concurrency, async
    /// settings).
    pub latest: Value,
    /// The ARN the caller named.
    pub arn: String,
    /// The qualifier the caller named (an alias, a version, or none).
    pub qualifier: Option<String>,
}

/// Finds the function and version a request runs.
pub fn target(
    store: &Store,
    region: &str,
    name: &str,
    qualifier: Option<&str>,
) -> Result<Target, Fault> {
    let db = store.db();
    let ctx = Ctx {
        db: &db,
        store,
        region: region.to_owned(),
        now: clock::now_millis(),
        input: Input::empty(),
        query: &[],
        names: Vec::new(),
        host: String::new(),
        changed: Default::default(),
    };
    let (config, version) = ctx.resolve(name, qualifier, true)?;
    let latest = ctx.function(name)?;
    let arn = match qualifier {
        Some(q) if !q.is_empty() => format!("{}:{q}", ctx.arn(name)),
        _ => ctx.arn(name),
    };
    Ok(Target {
        region: region.to_owned(),
        name: name.to_owned(),
        version,
        config,
        latest,
        arn,
        qualifier: qualifier.filter(|q| !q.is_empty()).map(str::to_owned),
    })
}

/// That a function may run now.
fn check_state(target: &Target) -> Result<(), Fault> {
    match target.config["State"].as_str() {
        Some("Active") | None => Ok(()),
        Some("Failed") => Err(Fault::new(
            502,
            "ResourceNotReadyException",
            format!(
                "The function {} can't run: {}",
                target.name,
                target.config["StateReason"]
                    .as_str()
                    .unwrap_or("it failed to get ready")
            ),
        )),
        Some(state) => Err(Fault::new(
            409,
            "ResourceConflictException",
            format!(
                "The operation cannot be performed at this time. The function is currently in the following state: {state}"
            ),
        )),
    }
}

fn header<'a>(call: &'a Call, name: &str) -> Option<&'a str> {
    call.headers.get(name).and_then(|v| v.to_str().ok())
}

/// `Invoke` and `InvokeAsync`.
pub async fn invoke(
    lambda: &Lambda,
    call: &Call,
    store: &Store,
    operation: &str,
    names: Vec<String>,
) -> Result<Reply, Fault> {
    let path_name = names.first().cloned().unwrap_or_default();
    let (name, qualifier) = super::wire::function_name(&path_name);
    let qualifier = qualifier.or_else(|| {
        call.query
            .iter()
            .find(|(k, _)| k == "Qualifier")
            .map(|(_, v)| v.clone())
    });
    let kind = if operation == "InvokeAsync" {
        "Event"
    } else {
        header(call, "x-amz-invocation-type").unwrap_or("RequestResponse")
    };
    let limit = if kind == "Event" { MAX_EVENT } else { MAX_SYNC };
    if call.body.len() > limit {
        return Err(Fault::new(
            413,
            "RequestTooLargeException",
            format!("Request must be smaller than {limit} bytes for the Invoke operation"),
        ));
    }
    if !call.body.is_empty() && serde_json::from_slice::<Value>(&call.body).is_err() {
        return Err(Fault::bad_request(
            "InvalidRequestContentException",
            "Could not parse request body into json: the payload must be JSON",
        ));
    }
    let target = target(store, &call.route.region, &name, qualifier.as_deref())?;
    check_state(&target)?;
    match kind {
        "DryRun" => Ok(Reply::empty(204)),
        "Event" => {
            let request_id = call.request_id.clone();
            let _ = lambda.later.send(Later {
                region: target.region.clone(),
                name: target.name.clone(),
                qualifier: target.qualifier.clone(),
                payload: call.body.clone(),
                request_id: request_id.clone(),
                attempt: 0,
                sent: clock::now_millis(),
            });
            let reply = if operation == "InvokeAsync" {
                Reply::new(202, "application/json", r#"{"Status":202}"#)
            } else {
                Reply::empty(202)
            };
            Ok(reply.header("x-amzn-requestid", &request_id))
        }
        "RequestResponse" => {
            let context = header(call, "x-amz-client-context").map(str::to_owned);
            let (ran, log) = run(
                &lambda.pool,
                store,
                &target,
                call.body.clone(),
                &call.request_id,
                context,
            )
            .await;
            let mut reply = answer(&ran, &target, &call.request_id)?;
            if header(call, "x-amz-log-type") == Some("Tail") {
                reply = reply.header("x-amz-log-result", &tail(&log));
            }
            Ok(reply)
        }
        other => Err(Fault::bad_request(
            "InvalidParameterValueException",
            format!("{other} isn't an invocation type: RequestResponse, Event or DryRun"),
        )),
    }
}

/// The last 4 KB of the log, in base64, as `X-Amz-Log-Result` has it.
fn tail(log: &str) -> String {
    let mut start = log.len().saturating_sub(4096);
    while !log.is_char_boundary(start) {
        start += 1;
    }
    crate::base64::encode(&log.as_bytes()[start..])
}

/// The error a run that didn't answer gives, as the caller sees it.
pub fn failure(outcome: &Outcome, request_id: &str, timeout: f64) -> Option<(String, Bytes)> {
    let body = |kind: &str, message: String| {
        (
            kind.to_owned(),
            Bytes::from(json!({ "errorType": kind, "errorMessage": message }).to_string()),
        )
    };
    match outcome {
        Outcome::Response(_) | Outcome::Throttled | Outcome::Failed(_) => None,
        Outcome::Error { kind, body: bytes } => Some((
            kind.clone().unwrap_or_else(|| "Unhandled".into()),
            bytes.clone(),
        )),
        Outcome::TimedOut => Some(body(
            "Sandbox.Timedout",
            format!("RequestId: {request_id} Error: Task timed out after {timeout:.2} seconds"),
        )),
        Outcome::Exited => Some(body(
            "Runtime.ExitError",
            format!("RequestId: {request_id} Error: Runtime exited without providing a reason"),
        )),
    }
}

/// The answer to a request that waited.
fn answer(ran: &Ran, target: &Target, request_id: &str) -> Result<Reply, Fault> {
    let timeout = target.config["Timeout"].as_f64().unwrap_or(3.0);
    let reply = match &ran.outcome {
        Outcome::Response(body) => Reply::new(200, "application/json", body.clone()),
        Outcome::Throttled => {
            return Err(
                Fault::new(429, "TooManyRequestsException", "Rate Exceeded.").with(
                    "Reason",
                    json!("ReservedFunctionConcurrentInvocationLimitExceeded"),
                ),
            );
        }
        Outcome::Failed(why) => {
            return Err(Fault::new(
                500,
                "ServiceException",
                format!("ferrocloud couldn't run the function: {why}"),
            ));
        }
        outcome => {
            let (_, body) = failure(outcome, request_id, timeout).unwrap_or_default();
            Reply::new(200, "application/json", body).header("x-amz-function-error", "Unhandled")
        }
    };
    Ok(reply
        .header("x-amz-executed-version", &target.version)
        .header("x-amzn-requestid", request_id))
}

/// What a function's environments are made from.
fn setup(store: &Store, target: &Target) -> Result<Setup, Fault> {
    let config = &target.config;
    let runtime = config["Runtime"].as_str().unwrap_or_default().to_owned();
    let handler = config["Handler"].as_str().unwrap_or_default().to_owned();
    let image_config = &config["ImageConfigResponse"]["ImageConfig"];
    let texts = |v: &Value| -> Option<Vec<String>> {
        v.as_array().map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
    };
    let (image, entrypoint, command, workdir) = match config["_image"].as_str() {
        Some(image) => (
            image.to_owned(),
            texts(&image_config["EntryPoint"]),
            texts(&image_config["Command"]),
            image_config["WorkingDirectory"].as_str().map(str::to_owned),
        ),
        None => {
            let image = code::image(&runtime).ok_or_else(|| {
                Fault::bad_request(
                    "InvalidRuntimeException",
                    format!("ferrocloud can't run {runtime}"),
                )
            })?;
            let entrypoint = runtime
                .starts_with("provided")
                .then(|| vec!["/var/task/bootstrap".to_owned()]);
            (image, entrypoint, Some(vec![handler.clone()]), None)
        }
    };
    let memory = config["MemorySize"].as_u64().unwrap_or(128);
    let log_group = config["LoggingConfig"]["LogGroup"]
        .as_str()
        .map_or_else(|| format!("/aws/lambda/{}", target.name), str::to_owned);
    let day = clock::iso8601(clock::now())[..10].replace('-', "/");
    let mut env = vec![
        format!("AWS_LAMBDA_FUNCTION_NAME={}", target.name),
        format!("AWS_LAMBDA_FUNCTION_VERSION={}", target.version),
        format!("AWS_LAMBDA_FUNCTION_MEMORY_SIZE={memory}"),
        format!("AWS_LAMBDA_LOG_GROUP_NAME={log_group}"),
        format!(
            "AWS_LAMBDA_LOG_STREAM_NAME={day}/[{}]{{environment}}",
            target.version
        ),
        "AWS_LAMBDA_INITIALIZATION_TYPE=on-demand".to_owned(),
        format!("AWS_REGION={}", target.region),
        format!("AWS_DEFAULT_REGION={}", target.region),
        "AWS_ACCESS_KEY_ID=ferrocloud".to_owned(),
        "AWS_SECRET_ACCESS_KEY=ferrocloud".to_owned(),
        "AWS_SESSION_TOKEN=ferrocloud".to_owned(),
        format!("AWS_ENDPOINT_URL=http://{{host}}:{}", crate::server::port()),
        "LAMBDA_TASK_ROOT=/var/task".to_owned(),
        "LAMBDA_RUNTIME_DIR=/var/runtime".to_owned(),
        "TZ=:UTC".to_owned(),
    ];
    if !handler.is_empty() {
        env.push(format!("_HANDLER={handler}"));
    }
    if !runtime.is_empty() {
        env.push(format!("AWS_EXECUTION_ENV=AWS_Lambda_{runtime}"));
    }
    if let Some(variables) = config["Environment"]["Variables"].as_object() {
        for (k, v) in variables {
            env.push(format!("{k}={}", v.as_str().unwrap_or_default()));
        }
    }
    let reserved = target.latest["_concurrency"].as_u64();
    let code_hex = config["_code"].as_str().map(str::to_owned);
    let layers: Vec<String> = config["_layers"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let root = store.files().to_path_buf();
    Ok(Setup {
        group: format!("{}:{}", group(&target.region, &target.name), target.version),
        key: format!(
            "{}:{}",
            config["RevisionId"].as_str().unwrap_or_default(),
            config["CodeSha256"].as_str().unwrap_or_default()
        ),
        labels: vec![("ferrocloud.function".into(), target.name.clone())],
        image,
        entrypoint,
        command,
        workdir,
        env,
        memory_mb: memory,
        timeout: Duration::from_secs(config["Timeout"].as_u64().unwrap_or(3)),
        concurrency: reserved.map_or(LOCAL_CONCURRENCY, |n| n as usize),
        throttle: reserved.is_some(),
        files: Arc::new(move || code::files(&root, code_hex.as_deref(), &layers)),
    })
}

/// Runs a request, and writes its lines and numbers. Gives back how it
/// went and its log, as written.
pub async fn run(
    pool: &Pool,
    store: &Store,
    target: &Target,
    payload: Bytes,
    request_id: &str,
    client_context: Option<String>,
) -> (Ran, String) {
    let setup = match setup(store, target) {
        Ok(setup) => setup,
        Err(fault) => {
            return (
                Ran {
                    outcome: Outcome::Failed(fault.message),
                    environment: String::new(),
                    environment_created: 0,
                    cold: false,
                    init_ms: 0.0,
                    started: clock::now_millis(),
                    duration_ms: 0.0,
                    lines: Vec::new(),
                    memory_used_mb: 0,
                },
                String::new(),
            );
        }
    };
    let mut headers = vec![(
        "lambda-runtime-invoked-function-arn".to_owned(),
        target.arn.clone(),
    )];
    if let Some(context) = client_context
        .and_then(|c| crate::base64::decode(&c))
        .and_then(|c| String::from_utf8(c).ok())
    {
        headers.push(("lambda-runtime-client-context".to_owned(), context));
    }
    let ran = pool
        .invoke(
            &setup,
            Request {
                id: request_id.to_owned(),
                payload: if payload.is_empty() {
                    Bytes::from_static(b"{}")
                } else {
                    payload
                },
                headers,
            },
        )
        .await;
    let log = write_log(store, target, &ran, request_id);
    record_metrics(store, target, &ran);
    (ran, log)
}

/// Lambda's lines for a run, written to the function's log group. Gives
/// back the run's text.
fn write_log(store: &Store, target: &Target, ran: &Ran, request_id: &str) -> String {
    if ran.environment.is_empty() {
        return String::new();
    }
    let config = &target.config;
    let version = &target.version;
    let mut lines: Vec<(u64, String)> = Vec::new();
    let runtime = config["Runtime"].as_str().unwrap_or("image");
    if ran.cold {
        lines.push((
            ran.environment_created,
            format!(
                "INIT_START Runtime Version: {runtime}\tRuntime Version ARN: arn:aws:lambda:{}::runtime:{runtime}",
                target.region
            ),
        ));
    }
    let (init, during): (Vec<_>, Vec<_>) = ran
        .lines
        .iter()
        .cloned()
        .partition(|(at, _)| *at < ran.started);
    lines.extend(init);
    lines.push((
        ran.started,
        format!("START RequestId: {request_id} Version: {version}"),
    ));
    let run_start = lines.len();
    lines.extend(during);
    let end = ran.started + ran.duration_ms as u64;
    if ran.outcome == Outcome::TimedOut {
        let timeout = config["Timeout"].as_f64().unwrap_or(3.0);
        lines.push((
            end,
            format!(
                "{} {request_id} Task timed out after {timeout:.2} seconds",
                clock::iso8601_millis(end)
            ),
        ));
    }
    lines.push((end, format!("END RequestId: {request_id}")));
    let memory = config["MemorySize"].as_u64().unwrap_or(128);
    let mut report = format!(
        "REPORT RequestId: {request_id}\tDuration: {:.2} ms\tBilled Duration: {} ms\tMemory Size: {memory} MB\tMax Memory Used: {} MB",
        ran.duration_ms,
        (ran.duration_ms.ceil() as u64).max(1),
        ran.memory_used_mb.max(1),
    );
    if ran.cold {
        report.push_str(&format!("\tInit Duration: {:.2} ms", ran.init_ms));
    }
    if matches!(ran.outcome, Outcome::TimedOut | Outcome::Exited) {
        report.push_str("\tStatus: timeout");
    }
    lines.push((end, report));
    // Times never go back, so lines stay in the order they were printed.
    let mut last = 0;
    for (at, _) in &mut lines {
        *at = (*at).max(last);
        last = *at;
    }
    let group_name = config["LoggingConfig"]["LogGroup"]
        .as_str()
        .map_or_else(|| format!("/aws/lambda/{}", target.name), str::to_owned);
    let day = clock::iso8601(ran.environment_created / 1000)[..10].replace('-', "/");
    let stream = format!("{day}/[{version}]{}", ran.environment);
    let _ = crate::journal::records::append(store, &target.region, &group_name, &stream, &lines);
    let text: Vec<&str> = lines[run_start.saturating_sub(1)..]
        .iter()
        .map(|(_, l)| l.as_str())
        .collect();
    let mut text = text.join("\n");
    text.push('\n');
    text
}

/// `AWS/Lambda`'s numbers for a run.
fn record_metrics(store: &Store, target: &Target, ran: &Ran) {
    let at = clock::now();
    let mut dimensions = vec![vec![("FunctionName", target.name.as_str())]];
    let resource = target
        .qualifier
        .as_ref()
        .map(|q| format!("{}:{q}", target.name));
    if let Some(resource) = &resource {
        dimensions.push(vec![
            ("FunctionName", target.name.as_str()),
            ("Resource", resource.as_str()),
        ]);
    }
    let mut data = Vec::new();
    for dims in &dimensions {
        let datum = |name: &str, unit: &str, value: f64| {
            Datum::value("AWS/Lambda", name, dims, unit, at, value)
        };
        if ran.outcome == Outcome::Throttled {
            data.push(datum("Throttles", "Count", 1.0));
            continue;
        }
        let error = !matches!(ran.outcome, Outcome::Response(_));
        data.push(datum("Invocations", "Count", 1.0));
        data.push(datum("Errors", "Count", if error { 1.0 } else { 0.0 }));
        data.push(datum("Duration", "Milliseconds", ran.duration_ms));
    }
    let _ = crate::metrics::records::record(store, &data);
}

/// An event that ran: whether it succeeded, and what to send on.
pub struct Finished {
    pub success: bool,
    pub record: Value,
}

/// What a destination is sent about an event, as Lambda writes it.
pub fn destination_record(later: &Later, target: &Target, ran: &Ran, retries: u32) -> Finished {
    let timeout = target.config["Timeout"].as_f64().unwrap_or(3.0);
    let (success, condition, response) = match &ran.outcome {
        Outcome::Response(body) => (true, "Success", parse(body)),
        Outcome::Throttled => (false, "EventAgeExceeded", Value::Null),
        Outcome::Failed(why) => (false, "RetriesExhausted", json!({ "errorMessage": why })),
        other => {
            let (_, body) = failure(other, &later.request_id, timeout).unwrap_or_default();
            (false, "RetriesExhausted", parse(&body))
        }
    };
    let mut response_context = json!({
        "statusCode": 200,
        "executedVersion": target.version,
    });
    if !success {
        response_context["functionError"] = json!("Unhandled");
    }
    let record = json!({
        "version": "1.0",
        "timestamp": clock::iso8601_millis(clock::now_millis()),
        "requestContext": {
            "requestId": later.request_id,
            "functionArn": target.arn,
            "condition": condition,
            "approximateInvokeCount": retries + 1,
        },
        "requestPayload": parse(&later.payload),
        "responseContext": response_context,
        "responsePayload": response,
    });
    Finished { success, record }
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(bytes)))
}
