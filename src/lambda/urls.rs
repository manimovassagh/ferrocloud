//! Function URLs: their settings, and serving them. A URL is
//! `http://<id>.lambda-url.<region>.localhost:<port>/`, on ferrocloud's own
//! port (`*.localhost` is the computer); a request to it runs the function
//! with an HTTP event (payload 2.0), and its answer becomes the response.
//! `AWS_IAM` URLs are served like `NONE` ones: ferrocloud doesn't check
//! signatures.

use bytes::Bytes;
use serde_json::{Map, Value, json};

use super::invoke;
use super::records::{self, URL};
use super::{Ctx, Lambda, conflict, internal, invalid, not_found, timestamp};
use crate::clock;
use crate::functions::pool::Outcome;
use crate::protocol::{Fault, Reply};
use crate::service::Call;
use crate::store::Store;

/// Whether a request was sent to a function URL.
pub fn is_url_host(host: &str) -> bool {
    host.contains(".lambda-url.")
}

/// The record's ID: the function, and the alias when there is one.
fn key(name: &str, qualifier: Option<&str>) -> String {
    match qualifier {
        Some(q) => format!("{name}:{q}"),
        None => name.to_owned(),
    }
}

fn function_and_qualifier(ctx: &Ctx) -> Result<(String, Option<String>), Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    ctx.function(&name)?;
    let qualifier = qualifier.filter(|q| !q.is_empty() && q != "$LATEST");
    if let Some(q) = &qualifier {
        if q.chars().all(|c| c.is_ascii_digit()) {
            return Err(invalid("A function URL's qualifier must be an alias"));
        }
        records::get(ctx.db, &ctx.region, records::ALIAS, &format!("{name}:{q}"))
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("Function not found: {}:{q}", ctx.arn(&name))))?;
    }
    Ok((name, qualifier))
}

fn check_settings(ctx: &Ctx, body: &mut Value) -> Result<(), Fault> {
    if let Some(auth) = ctx.input.text("AuthType") {
        if !["NONE", "AWS_IAM"].contains(&auth) {
            return Err(invalid(format!(
                "{auth} isn't an AuthType: NONE or AWS_IAM"
            )));
        }
        body["AuthType"] = json!(auth);
    }
    if let Some(mode) = ctx.input.text("InvokeMode") {
        if !["BUFFERED", "RESPONSE_STREAM"].contains(&mode) {
            return Err(invalid(format!(
                "{mode} isn't an InvokeMode: BUFFERED or RESPONSE_STREAM"
            )));
        }
        body["InvokeMode"] = json!(mode);
    }
    if let Some(cors) = ctx.input.object("Cors") {
        body["Cors"] = Value::Object(cors.clone());
    }
    Ok(())
}

fn port(ctx: &Ctx) -> String {
    ctx.host
        .rsplit_once(':')
        .map_or_else(|| crate::server::port().to_string(), |(_, p)| p.to_owned())
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = function_and_qualifier(ctx)?;
    if ctx.input.text("AuthType").is_none() {
        return Err(invalid("AuthType is required"));
    }
    let id: String = crate::protocol::request_id()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .take(32)
        .collect();
    let arn = match &qualifier {
        Some(q) => format!("{}:{q}", ctx.arn(&name)),
        None => ctx.arn(&name),
    };
    let now = timestamp(ctx.now);
    let mut body = json!({
        "FunctionUrl": format!("http://{id}.lambda-url.{}.localhost:{}/", ctx.region, port(ctx)),
        "FunctionArn": arn,
        "InvokeMode": "BUFFERED",
        "CreationTime": now,
        "LastModifiedTime": now,
        "_id": id,
    });
    check_settings(ctx, &mut body)?;
    if !records::add(
        ctx.db,
        &ctx.region,
        URL,
        &key(&name, qualifier.as_deref()),
        &body,
    )
    .map_err(internal)?
    {
        return Err(conflict(format!(
            "Failed to create function url config for [functionArn = {arn}]. Error message:  FunctionUrlConfig exists for this Lambda function"
        )));
    }
    let mut out = records::public(&body);
    if let Some(map) = out.as_object_mut() {
        map.remove("LastModifiedTime");
    }
    Ok(out)
}

fn found(ctx: &Ctx) -> Result<(String, Value), Fault> {
    let (name, qualifier) = function_and_qualifier(ctx)?;
    let id = key(&name, qualifier.as_deref());
    let body = records::get(ctx.db, &ctx.region, URL, &id)
        .map_err(internal)?
        .ok_or_else(|| not_found("The resource you requested does not exist."))?;
    Ok((id, body))
}

pub fn get(ctx: &Ctx) -> Result<Value, Fault> {
    Ok(records::public(&found(ctx)?.1))
}

pub fn update(ctx: &Ctx) -> Result<Value, Fault> {
    let (id, mut body) = found(ctx)?;
    check_settings(ctx, &mut body)?;
    body["LastModifiedTime"] = json!(timestamp(ctx.now));
    records::put(ctx.db, &ctx.region, URL, &id, &body).map_err(internal)?;
    Ok(records::public(&body))
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let (id, _) = found(ctx)?;
    records::delete(ctx.db, &ctx.region, URL, &id).map_err(internal)?;
    Ok(json!({}))
}

pub fn list(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    ctx.function(&name)?;
    let configs: Vec<Value> = records::list(ctx.db, &ctx.region, URL, "")
        .map_err(internal)?
        .into_iter()
        .filter(|(id, _)| id == &name || id.starts_with(&format!("{name}:")))
        .map(|(_, body)| records::public(&body))
        .collect();
    Ok(json!({ "FunctionUrlConfigs": configs }))
}

/// Serves a request to a function URL.
pub async fn serve(lambda: &Lambda, call: Call, store: &Store) -> Result<Reply, Fault> {
    let host = call.route.host.clone();
    let id = host.split('.').next().unwrap_or_default().to_owned();
    let found = {
        let db = store.db();
        records::everywhere(&db, URL)
            .map_err(internal)?
            .into_iter()
            .find(|(_, _, body)| body["_id"] == id.as_str())
    };
    let Some((region, key, config)) = found else {
        return Ok(Reply::new(404, "application/json", r#"{"Message":null}"#));
    };
    let cors = config["Cors"].as_object().cloned().unwrap_or_default();
    let origin = call
        .headers
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if call.method == hyper::Method::OPTIONS && !cors.is_empty() {
        return Ok(with_cors(Reply::empty(200), &cors, origin.as_deref(), true));
    }
    super::engine_ready(lambda.pool.engine()).await?;
    let (name, qualifier) = match key.split_once(':') {
        Some((n, q)) => (n.to_owned(), Some(q.to_owned())),
        None => (key.clone(), None),
    };
    let target = invoke::target(store, &region, &name, qualifier.as_deref())?;
    let event = event(&call, &id, &host);
    let (ran, _) = invoke::run(
        &lambda.pool,
        store,
        &target,
        Bytes::from(event.to_string()),
        &call.request_id,
        None,
    )
    .await;
    let reply = match &ran.outcome {
        Outcome::Response(body) => response(body),
        Outcome::Throttled => {
            Reply::new(429, "application/json", r#"{"Message":"Rate Exceeded."}"#)
        }
        _ => Reply::new(
            502,
            "application/json",
            r#"{"Message":"Internal Server Error"}"#,
        ),
    };
    Ok(with_cors(reply, &cors, origin.as_deref(), false)
        .header("x-amzn-requestid", &call.request_id))
}

/// A URL's CORS headers.
fn with_cors(
    mut reply: Reply,
    cors: &Map<String, Value>,
    origin: Option<&str>,
    preflight: bool,
) -> Reply {
    let Some(origin) = origin else { return reply };
    let list = |field: &str| -> Vec<String> {
        cors.get(field)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let origins = list("AllowOrigins");
    if !origins.iter().any(|o| o == "*" || o == origin) {
        return reply;
    }
    let allowed = if origins.iter().any(|o| o == "*") {
        "*"
    } else {
        origin
    };
    reply = reply.header("access-control-allow-origin", allowed);
    if cors.get("AllowCredentials").and_then(Value::as_bool) == Some(true) {
        reply = reply.header("access-control-allow-credentials", "true");
    }
    let exposed = list("ExposeHeaders");
    if !exposed.is_empty() {
        reply = reply.header("access-control-expose-headers", &exposed.join(","));
    }
    if preflight {
        for (field, header) in [
            ("AllowMethods", "access-control-allow-methods"),
            ("AllowHeaders", "access-control-allow-headers"),
        ] {
            let values = list(field);
            if !values.is_empty() {
                reply = reply.header(header, &values.join(","));
            }
        }
        if let Some(age) = cors.get("MaxAge").and_then(Value::as_u64) {
            reply = reply.header("access-control-max-age", &age.to_string());
        }
    }
    reply
}

/// The event a URL request gives the function (payload 2.0).
fn event(call: &Call, id: &str, host: &str) -> Value {
    let mut headers = Map::new();
    let mut cookies = Vec::new();
    for (name, value) in &call.headers {
        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
        if name.as_str() == "cookie" {
            cookies.extend(value.split(';').map(|c| c.trim().to_owned()));
            continue;
        }
        match headers.get_mut(name.as_str()) {
            Some(Value::String(existing)) => {
                existing.push(',');
                existing.push_str(&value);
            }
            _ => {
                headers.insert(name.as_str().to_owned(), json!(value));
            }
        }
    }
    let mut parameters = Map::new();
    for (k, v) in &call.query {
        match parameters.get_mut(k) {
            Some(Value::String(existing)) => {
                existing.push(',');
                existing.push_str(v);
            }
            _ => {
                parameters.insert(k.clone(), json!(v));
            }
        }
    }
    let raw_query: Vec<String> = call
        .query
        .iter()
        .map(|(k, v)| {
            if v.is_empty() {
                k.clone()
            } else {
                format!("{k}={v}")
            }
        })
        .collect();
    let now = clock::now_millis();
    let user_agent = call
        .headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let mut event = json!({
        "version": "2.0",
        "routeKey": "$default",
        "rawPath": call.path,
        "rawQueryString": raw_query.join("&"),
        "headers": headers,
        "requestContext": {
            "accountId": "anonymous",
            "apiId": id,
            "domainName": host,
            "domainPrefix": id,
            "http": {
                "method": call.method.as_str(),
                "path": call.path,
                "protocol": "HTTP/1.1",
                "sourceIp": "127.0.0.1",
                "userAgent": user_agent,
            },
            "requestId": call.request_id,
            "routeKey": "$default",
            "stage": "$default",
            "time": clock::http_date(now / 1000),
            "timeEpoch": now,
        },
        "isBase64Encoded": false,
    });
    if !cookies.is_empty() {
        event["cookies"] = json!(cookies);
    }
    if !parameters.is_empty() {
        event["queryStringParameters"] = Value::Object(parameters);
    }
    if !call.body.is_empty() {
        match std::str::from_utf8(&call.body) {
            Ok(text) => event["body"] = json!(text),
            Err(_) => {
                event["body"] = json!(crate::base64::encode(&call.body));
                event["isBase64Encoded"] = json!(true);
            }
        }
    }
    event
}

/// The HTTP response for what the function answered: an object with
/// `statusCode` says it all, anything else is the body.
fn response(body: &[u8]) -> Reply {
    let parsed: Option<Value> = serde_json::from_slice(body).ok();
    let Some(Value::Object(answer)) = parsed.filter(|v| v.get("statusCode").is_some()) else {
        return Reply::new(200, "application/json", Bytes::copy_from_slice(body));
    };
    let status = answer["statusCode"].as_u64().unwrap_or(200) as u16;
    let text = match answer.get("body") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let bytes = if answer.get("isBase64Encoded").and_then(Value::as_bool) == Some(true) {
        crate::base64::decode(&text).unwrap_or_default()
    } else {
        text.into_bytes()
    };
    let mut reply = Reply::empty(status);
    reply.body = bytes.into();
    let mut typed = false;
    if let Some(headers) = answer.get("headers").and_then(Value::as_object) {
        for (name, value) in headers {
            typed |= name.eq_ignore_ascii_case("content-type");
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            reply = reply.header(&name.to_ascii_lowercase(), &value);
        }
    }
    if !typed {
        reply = reply.header("content-type", "application/json");
    }
    if let Some(cookies) = answer.get("cookies").and_then(Value::as_array) {
        for cookie in cookies.iter().filter_map(Value::as_str) {
            reply = reply.header("set-cookie", cookie);
        }
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_responses() {
        let reply = response(br#"{"statusCode":201,"headers":{"Content-Type":"text/plain"},"body":"hi","cookies":["a=1"]}"#);
        assert_eq!(reply.status, 201);
        assert_eq!(&reply.body[..], b"hi");
        assert!(
            reply
                .headers
                .contains(&("content-type".into(), "text/plain".into()))
        );
        assert!(reply.headers.contains(&("set-cookie".into(), "a=1".into())));
        let reply = response(br#"{"message":"plain"}"#);
        assert_eq!(reply.status, 200);
        assert_eq!(&reply.body[..], br#"{"message":"plain"}"#);
    }

    #[test]
    fn url_hosts() {
        assert!(is_url_host("abc.lambda-url.us-east-1.localhost:4566"));
        assert!(!is_url_host("localhost:4566"));
    }
}
