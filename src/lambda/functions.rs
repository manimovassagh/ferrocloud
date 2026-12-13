//! Functions: creating, reading, listing, updating and deleting them, and
//! their versions.

use serde_json::{Map, Value, json};

use super::code::{self, Kept};
use super::records::{self, ALIAS, FUNCTION, VERSION, public};
use super::{
    Ctx, check_revision, conflict, internal, invalid, not_found, object, revision, timestamp,
};
use crate::protocol::Fault;

/// Variables AWS keeps for itself.
const RESERVED: &[&str] = &[
    "_HANDLER",
    "_X_AMZN_TRACE_ID",
    "AWS_ACCESS_KEY",
    "AWS_ACCESS_KEY_ID",
    "AWS_DEFAULT_REGION",
    "AWS_EXECUTION_ENV",
    "AWS_LAMBDA_FUNCTION_MEMORY_SIZE",
    "AWS_LAMBDA_FUNCTION_NAME",
    "AWS_LAMBDA_FUNCTION_VERSION",
    "AWS_LAMBDA_INITIALIZATION_TYPE",
    "AWS_LAMBDA_LOG_GROUP_NAME",
    "AWS_LAMBDA_LOG_STREAM_NAME",
    "AWS_LAMBDA_RUNTIME_API",
    "AWS_REGION",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "LAMBDA_RUNTIME_DIR",
    "LAMBDA_TASK_ROOT",
];

fn check_name(name: &str) -> Result<(), Fault> {
    let ok = (1..=64).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "1 validation error detected: Value '{name}' at 'functionName' failed to satisfy constraint: Member must satisfy regular expression pattern: (arn:(aws[a-zA-Z-]*)?:lambda:)?([a-z]{{2}}(-gov)?-[a-z]+-\\d{{1}}:)?(\\d{{12}}:)?(function:)?([a-zA-Z0-9-_]+)(:(\\$LATEST|[a-zA-Z0-9-_]+))?"
        )))
    }
}

/// Copies the settings a request may give (on create and on update) into
/// `config`.
fn apply_settings(ctx: &Ctx, config: &mut Value) -> Result<(), Fault> {
    let input = &ctx.input;
    if let Some(role) = input.text("Role") {
        if !role.starts_with("arn:aws:iam::") || !role.contains(":role/") {
            return Err(invalid(format!(
                "The role defined for the function cannot be assumed by Lambda. ({role})"
            )));
        }
        config["Role"] = json!(role);
    }
    for field in ["Handler", "Description", "KMSKeyArn"] {
        if let Some(text) = input.text(field) {
            config[field] = json!(text);
        }
    }
    if let Some(runtime) = input.text("Runtime") {
        if !code::RUNTIMES.contains(&runtime) {
            return Err(invalid(format!(
                "Value {runtime} at 'runtime' failed to satisfy constraint: Member must satisfy enum value set: {:?}",
                code::RUNTIMES
            )));
        }
        config["Runtime"] = json!(runtime);
    }
    if let Some(timeout) = input.number("Timeout") {
        if !(1..=900).contains(&timeout) {
            return Err(invalid("Timeout must be between 1 and 900 seconds"));
        }
        config["Timeout"] = json!(timeout);
    }
    if let Some(memory) = input.number("MemorySize") {
        if !(128..=10_240).contains(&memory) {
            return Err(invalid("MemorySize must be between 128 and 10240 MB"));
        }
        config["MemorySize"] = json!(memory);
    }
    if let Some(environment) = input.object("Environment") {
        let variables = environment
            .get("Variables")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let reserved: Vec<&String> = variables
            .keys()
            .filter(|k| RESERVED.contains(&k.as_str()))
            .collect();
        if !reserved.is_empty() {
            return Err(invalid(format!(
                "Lambda was unable to configure your environment variables because the environment variables you have provided contains reserved keys that are currently not supported for modification. Reserved keys used in this request: {}",
                reserved
                    .iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            )));
        }
        if variables.values().any(|v| !v.is_string()) {
            return Err(invalid("Environment variables must be text"));
        }
        if variables.is_empty() {
            if let Some(map) = config.as_object_mut() {
                map.remove("Environment");
            }
        } else {
            config["Environment"] = json!({ "Variables": variables });
        }
    }
    if let Some(tracing) = input.object("TracingConfig") {
        config["TracingConfig"] =
            json!({ "Mode": tracing.get("Mode").cloned().unwrap_or(json!("PassThrough")) });
    }
    if let Some(vpc) = input.object("VpcConfig") {
        let mut vpc = vpc.clone();
        let subnets = vpc
            .get("SubnetIds")
            .and_then(Value::as_array)
            .is_some_and(|s| !s.is_empty());
        if subnets {
            // The subnets' VPC, as AWS reports it.
            let first = vpc["SubnetIds"][0].as_str().unwrap_or_default().to_owned();
            vpc.insert("VpcId".into(), json!(vpc_of(ctx, &first)));
        }
        vpc.entry("SubnetIds").or_insert(json!([]));
        vpc.entry("SecurityGroupIds").or_insert(json!([]));
        vpc.entry("Ipv6AllowedForDualStack").or_insert(json!(false));
        config["VpcConfig"] = Value::Object(vpc);
    }
    if let Some(dead_letter) = input.object("DeadLetterConfig") {
        config["DeadLetterConfig"] = Value::Object(dead_letter.clone());
    }
    if let Some(storage) = input.object("EphemeralStorage") {
        let size = storage.get("Size").and_then(Value::as_i64).unwrap_or(512);
        if !(512..=10_240).contains(&size) {
            return Err(invalid(
                "EphemeralStorage.Size must be between 512 and 10240 MB",
            ));
        }
        config["EphemeralStorage"] = json!({ "Size": size });
    }
    if let Some(logging) = input.object("LoggingConfig") {
        let mut current = config["LoggingConfig"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        current.extend(logging.clone());
        config["LoggingConfig"] = Value::Object(current);
    }
    if let Some(image) = input.object("ImageConfig") {
        config["ImageConfigResponse"] = json!({ "ImageConfig": image });
    }
    if input.value("Layers").is_some() {
        let mut layers = Vec::new();
        let mut kept = Vec::new();
        for arn in input.texts("Layers") {
            let (size, hex) = super::layers::find_version(ctx, &arn)?;
            layers.push(json!({ "Arn": arn, "CodeSize": size }));
            kept.push(json!(hex));
        }
        if layers.len() > 5 {
            return Err(invalid("A function can have at most 5 layers"));
        }
        config["Layers"] = json!(layers);
        config["_layers"] = json!(kept);
        if layers.is_empty()
            && let Some(map) = config.as_object_mut()
        {
            map.remove("Layers");
        }
    }
    if let Some(snap) = input.object("SnapStart") {
        config["SnapStart"] = json!({
            "ApplyOn": snap.get("ApplyOn").cloned().unwrap_or(json!("None")),
            "OptimizationStatus": "Off",
        });
    }
    Ok(())
}

/// The VPC a subnet is in, from EC2's records.
fn vpc_of(ctx: &Ctx, subnet: &str) -> String {
    let found: Option<String> = ctx
        .db
        .query_row(
            "SELECT body FROM ec2_resources WHERE id = ?1",
            [subnet],
            |row| row.get(0),
        )
        .ok();
    found
        .and_then(|body| serde_json::from_str::<Value>(&body).ok())
        .and_then(|s| s["vpcId"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The code a request gives, kept: a zip, or an image.
enum Given {
    Zip(Kept),
    Image(String),
}

fn given_code(ctx: &Ctx, code: &Map<String, Value>) -> Result<Option<Given>, Fault> {
    if let Some(image) = code.get("ImageUri").and_then(Value::as_str) {
        return Ok(Some(Given::Image(image.to_owned())));
    }
    match code::zip_from(ctx.store, code)? {
        Some(bytes) => Ok(Some(Given::Zip(code::keep(ctx.store, &bytes)?))),
        None => Ok(None),
    }
}

fn set_code(config: &mut Value, given: &Given) {
    match given {
        Given::Zip(kept) => {
            config["CodeSha256"] = json!(kept.sha256);
            config["CodeSize"] = json!(kept.size);
            config["_code"] = json!(kept.hex);
            if let Some(map) = config.as_object_mut() {
                map.remove("_image");
            }
        }
        Given::Image(uri) => {
            // The digest of the name: ferrocloud doesn't read the image.
            let digest = crate::functions::sha256::digest(uri.as_bytes());
            config["CodeSha256"] = json!(
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
            config["CodeSize"] = json!(0);
            config["_image"] = json!(uri);
            if let Some(map) = config.as_object_mut() {
                map.remove("_code");
            }
        }
    }
}

/// The state a change leaves it in until the worker has it ready.
fn updating(config: &mut Value, now: u64) {
    config["LastModified"] = json!(timestamp(now));
    config["RevisionId"] = json!(revision());
    config["LastUpdateStatus"] = json!("InProgress");
    config["LastUpdateStatusReason"] = json!("The function is being created.");
    config["LastUpdateStatusReasonCode"] = json!("Creating");
}

/// That no change is still being made.
fn not_busy(ctx: &Ctx, config: &Value) -> Result<(), Fault> {
    if config["State"] == "Pending" || config["LastUpdateStatus"] == "InProgress" {
        return Err(conflict(format!(
            "The operation cannot be performed at this time. An update is in progress for resource: {}",
            config["FunctionArn"].as_str().unwrap_or(&ctx.arn(""))
        )));
    }
    Ok(())
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let input = &ctx.input;
    let name = input.required("FunctionName", "InvalidParameterValueException")?;
    let (name, _) = super::wire::function_name(name);
    check_name(&name)?;
    if input.text("Role").is_none() {
        return Err(invalid("Role is required"));
    }
    let package = input.text("PackageType").unwrap_or("Zip");
    let code = object(input, "Code");
    let given = given_code(ctx, &code)?
        .ok_or_else(|| invalid("Code is required: ZipFile, S3Bucket and S3Key, or ImageUri"))?;
    match (&given, package) {
        (Given::Zip(_), "Zip") => {
            if input.text("Runtime").is_none() || input.text("Handler").is_none() {
                return Err(invalid(
                    "Runtime and Handler are required for a function from a .zip file",
                ));
            }
        }
        (Given::Image(_), "Image") => {}
        _ => {
            return Err(invalid(format!(
                "Please provide {} for a function whose PackageType is {package}",
                if package == "Image" {
                    "ImageUri"
                } else {
                    "a .zip file"
                }
            )));
        }
    }
    let arn = ctx.arn(&name);
    let mut config = json!({
        "FunctionName": name,
        "FunctionArn": arn,
        "Description": "",
        "Timeout": 3,
        "MemorySize": 128,
        "Version": "$LATEST",
        "TracingConfig": { "Mode": "PassThrough" },
        "PackageType": package,
        "Architectures": input.value("Architectures").cloned().unwrap_or(json!(["x86_64"])),
        "EphemeralStorage": { "Size": 512 },
        "SnapStart": { "ApplyOn": "None", "OptimizationStatus": "Off" },
        "LoggingConfig": { "LogFormat": "Text", "LogGroup": format!("/aws/lambda/{name}") },
        "State": "Pending",
        "StateReason": "The function is being created.",
        "StateReasonCode": "Creating",
        "_tags": input.object("Tags").cloned().unwrap_or_default(),
        "_next": 1,
    });
    apply_settings(ctx, &mut config)?;
    set_code(&mut config, &given);
    config["LastModified"] = json!(timestamp(ctx.now));
    config["RevisionId"] = json!(revision());
    if let Some(runtime) = config["Runtime"].as_str() {
        config["RuntimeVersionConfig"] = json!({
            "RuntimeVersionArn": format!("arn:aws:lambda:{}::runtime:{runtime}", ctx.region),
        });
    }
    if !records::add(ctx.db, &ctx.region, FUNCTION, &name, &config).map_err(internal)? {
        return Err(conflict(format!("Function already exist: {name}")));
    }
    ctx.changed
        .borrow_mut()
        .push(super::group(&ctx.region, &name));
    if input.flag("Publish") == Some(true) {
        // Published once it's ready, as AWS does.
        config["_publish"] = json!(true);
        records::put(ctx.db, &ctx.region, FUNCTION, &name, &config).map_err(internal)?;
    }
    Ok(public(&config))
}

/// Where GetFunction says the code is.
fn location(ctx: &Ctx, config: &Value) -> Value {
    match config["_image"].as_str() {
        Some(image) => {
            json!({ "RepositoryType": "ECR", "ImageUri": image, "ResolvedImageUri": image })
        }
        None => {
            let host = if ctx.host.is_empty() {
                format!("localhost:{}", crate::server::port())
            } else {
                ctx.host.clone()
            };
            json!({
                "RepositoryType": "S3",
                "Location": format!(
                    "http://{host}/_ferrocloud/lambda/code/{}.zip",
                    config["_code"].as_str().unwrap_or_default()
                ),
            })
        }
    }
}

/// A version's settings, with its ARN qualified as asked.
fn qualified(config: &Value, arn: Option<String>) -> Value {
    let mut out = public(config);
    if let Some(arn) = arn {
        out["FunctionArn"] = json!(arn);
    }
    out
}

pub fn get(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let (config, _) = ctx.resolve(&name, qualifier.as_deref(), false)?;
    let latest = ctx.function(&name)?;
    let arn = qualifier
        .as_ref()
        .map(|q| format!("{}:{q}", ctx.arn(&name)));
    let mut out = json!({
        "Configuration": qualified(&config, arn),
        "Code": location(ctx, &config),
    });
    let tags = &latest["_tags"];
    if tags.as_object().is_some_and(|t| !t.is_empty()) {
        out["Tags"] = tags.clone();
    }
    if let Some(reserved) = latest["_concurrency"].as_u64() {
        out["Concurrency"] = json!({ "ReservedConcurrentExecutions": reserved });
    }
    Ok(out)
}

pub fn get_configuration(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let (config, _) = ctx.resolve(&name, qualifier.as_deref(), false)?;
    let arn = qualifier
        .as_ref()
        .map(|q| format!("{}:{q}", ctx.arn(&name)));
    Ok(qualified(&config, arn))
}

/// A page of a list: from `Marker`, at most `MaxItems`.
fn page(ctx: &Ctx, items: Vec<Value>, field: &str) -> Value {
    let skip: usize = ctx
        .param("Marker")
        .and_then(|m| m.parse().ok())
        .unwrap_or(0);
    let limit: usize = ctx
        .param("MaxItems")
        .and_then(|m| m.parse().ok())
        .unwrap_or(50)
        .clamp(1, 10_000);
    let total = items.len();
    let page: Vec<Value> = items.into_iter().skip(skip).take(limit).collect();
    let mut out = json!({ field: page });
    if skip + limit < total {
        out["NextMarker"] = json!((skip + limit).to_string());
    }
    out
}

pub fn list(ctx: &Ctx) -> Result<Value, Fault> {
    let all_versions = ctx.param("FunctionVersion") == Some("ALL");
    let mut items = Vec::new();
    for (name, config) in records::list(ctx.db, &ctx.region, FUNCTION, "").map_err(internal)? {
        items.push(public(&config));
        if all_versions {
            for (_, version) in versions_of(ctx, &name)? {
                items.push(public(&version));
            }
        }
    }
    Ok(page(ctx, items, "Functions"))
}

/// A function's published versions, in number order.
fn versions_of(ctx: &Ctx, name: &str) -> Result<Vec<(u64, Value)>, Fault> {
    let mut found: Vec<(u64, Value)> =
        records::list(ctx.db, &ctx.region, VERSION, &format!("{name}:"))
            .map_err(internal)?
            .into_iter()
            .filter_map(|(id, v)| Some((id.rsplit_once(':')?.1.parse().ok()?, v)))
            .collect();
    found.sort_by_key(|(n, _)| *n);
    Ok(found)
}

pub fn versions(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let latest = ctx.function(&name)?;
    let mut items = vec![public(&latest)];
    items.extend(versions_of(ctx, &name)?.iter().map(|(_, v)| public(v)));
    Ok(page(ctx, items, "Versions"))
}

pub fn update_code(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let mut config = ctx.function(&name)?;
    check_revision(&ctx.input, &config)?;
    not_busy(ctx, &config)?;
    let mut code = Map::new();
    for field in [
        "ZipFile",
        "S3Bucket",
        "S3Key",
        "S3ObjectVersion",
        "ImageUri",
    ] {
        if let Some(value) = ctx.input.value(field) {
            code.insert(field.to_owned(), value.clone());
        }
    }
    let given = given_code(ctx, &code)?.ok_or_else(|| {
        invalid(
            "Please provide a source for function code: ZipFile, S3Bucket and S3Key, or ImageUri",
        )
    })?;
    match (&given, config["PackageType"].as_str()) {
        (Given::Zip(_), Some("Image")) => {
            return Err(invalid(
                "Please provide ImageUri when updating a function with packageType Image.",
            ));
        }
        (Given::Image(_), Some("Zip")) => {
            return Err(invalid(
                "Please don't provide ImageUri when updating a function with packageType Zip.",
            ));
        }
        _ => {}
    }
    if ctx.input.flag("DryRun") == Some(true) {
        let mut preview = config.clone();
        set_code(&mut preview, &given);
        return Ok(public(&preview));
    }
    if let Some(architectures) = ctx.input.value("Architectures") {
        config["Architectures"] = architectures.clone();
    }
    set_code(&mut config, &given);
    updating(&mut config, ctx.now);
    if ctx.input.flag("Publish") == Some(true) {
        config["_publish"] = json!(true);
    }
    ctx.save_function(&name, &config)?;
    Ok(public(&config))
}

pub fn update_configuration(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let mut config = ctx.function(&name)?;
    check_revision(&ctx.input, &config)?;
    not_busy(ctx, &config)?;
    apply_settings(ctx, &mut config)?;
    updating(&mut config, ctx.now);
    config["LastUpdateStatusReason"] = json!("The function is being updated.");
    config["LastUpdateStatusReasonCode"] = json!("Updating");
    ctx.save_function(&name, &config)?;
    Ok(public(&config))
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    ctx.function(&name)?;
    match qualifier.as_deref() {
        None | Some("") => {
            records::delete_function(ctx.db, &ctx.region, &name).map_err(internal)?;
        }
        Some("$LATEST") => {
            return Err(invalid(
                "$LATEST version cannot be deleted without deleting the function.",
            ));
        }
        Some(version) => {
            let aliased = records::list(ctx.db, &ctx.region, ALIAS, &format!("{name}:"))
                .map_err(internal)?
                .into_iter()
                .any(|(_, a)| a["FunctionVersion"] == version);
            if aliased {
                return Err(conflict(format!(
                    "Unable to delete version because the following aliases reference it: the version {version} has aliases"
                )));
            }
            if !records::delete(ctx.db, &ctx.region, VERSION, &format!("{name}:{version}"))
                .map_err(internal)?
            {
                return Err(not_found(format!(
                    "Function not found: {}:{version}",
                    ctx.arn(&name)
                )));
            }
        }
    }
    ctx.changed
        .borrow_mut()
        .push(super::group(&ctx.region, &name));
    Ok(json!({}))
}

/// What makes two versions the same: their code and settings.
fn same_version(a: &Value, b: &Value) -> bool {
    let strip = |v: &Value| {
        let mut v = public(v);
        if let Some(map) = v.as_object_mut() {
            for field in [
                "Version",
                "FunctionArn",
                "LastModified",
                "RevisionId",
                "Description",
                "State",
                "StateReason",
                "StateReasonCode",
                "LastUpdateStatus",
                "LastUpdateStatusReason",
                "LastUpdateStatusReasonCode",
            ] {
                map.remove(field);
            }
        }
        v
    };
    strip(a) == strip(b)
}

/// Publishes `$LATEST` as a version, unless the newest one is the same.
pub fn publish_version(ctx: &Ctx, name: &str, description: Option<&str>) -> Result<Value, Fault> {
    let mut latest = ctx.function(name)?;
    if latest["State"] != "Active" || latest["LastUpdateStatus"] == "InProgress" {
        return Err(conflict(format!(
            "The operation cannot be performed at this time. An update is in progress for resource: {}",
            ctx.arn(name)
        )));
    }
    if let Some((_, newest)) = versions_of(ctx, name)?.pop()
        && same_version(&newest, &latest)
    {
        return Ok(public(&newest));
    }
    let number = latest["_next"].as_u64().unwrap_or(1);
    let mut version = latest.clone();
    if let Some(map) = version.as_object_mut() {
        for field in [
            "_tags",
            "_policy",
            "_eventConfig",
            "_concurrency",
            "_next",
            "_publish",
        ] {
            map.remove(field);
        }
    }
    version["Version"] = json!(number.to_string());
    version["FunctionArn"] = json!(format!("{}:{number}", ctx.arn(name)));
    version["RevisionId"] = json!(revision());
    if let Some(description) = description {
        version["Description"] = json!(description);
    }
    records::put(
        ctx.db,
        &ctx.region,
        VERSION,
        &format!("{name}:{number}"),
        &version,
    )
    .map_err(internal)?;
    latest["_next"] = json!(number + 1);
    records::put(ctx.db, &ctx.region, FUNCTION, name, &latest).map_err(internal)?;
    Ok(public(&version))
}

pub fn publish(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let latest = ctx.function(&name)?;
    check_revision(&ctx.input, &latest)?;
    if let Some(sha) = ctx.input.text("CodeSha256")
        && Some(sha) != latest["CodeSha256"].as_str()
    {
        return Err(invalid(format!(
            "CodeSHA256 ({sha}) is different from current CodeSHA256 in $LATEST ({}). Please try again with the CodeSHA256 in $LATEST.",
            latest["CodeSha256"].as_str().unwrap_or_default()
        )));
    }
    publish_version(ctx, &name, ctx.input.text("Description"))
}
