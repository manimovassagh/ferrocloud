//! A function's other settings: aliases (with weights), reserved
//! concurrency, permissions (kept, not enforced), tags, what happens to
//! events (retries and destinations), and the account's.

use serde_json::{Map, Value, json};

use super::records::{self, ALIAS, FUNCTION, VERSION};
use super::{Ctx, check_revision, conflict, internal, invalid, not_found, revision};
use crate::protocol::Fault;

fn alias_name(ctx: &Ctx) -> String {
    ctx.name(1).to_owned()
}

fn alias_arn(ctx: &Ctx, name: &str, alias: &str) -> String {
    format!("{}:{alias}", ctx.arn(name))
}

/// That the version is there: `$LATEST` or a published one.
fn check_version(ctx: &Ctx, name: &str, version: &str) -> Result<(), Fault> {
    if version == "$LATEST" {
        return Ok(());
    }
    records::get(ctx.db, &ctx.region, VERSION, &format!("{name}:{version}"))
        .map_err(internal)?
        .map(drop)
        .ok_or_else(|| not_found(format!("Function not found: {}:{version}", ctx.arn(name))))
}

/// The routing a request gives, checked: other versions' weights, or
/// null for none.
fn routing(ctx: &Ctx, name: &str) -> Result<Option<Value>, Fault> {
    let Some(config) = ctx.input.object("RoutingConfig") else {
        return Ok(None);
    };
    let weights = config
        .get("AdditionalVersionWeights")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (version, weight) in &weights {
        check_version(ctx, name, version)?;
        let weight = weight.as_f64().unwrap_or(-1.0);
        if !(0.0..=1.0).contains(&weight) {
            return Err(invalid("A version's weight must be between 0.0 and 1.0"));
        }
    }
    // No weights is no routing, as AWS answers it.
    Ok(Some(if weights.is_empty() {
        Value::Null
    } else {
        json!({ "AdditionalVersionWeights": weights })
    }))
}

/// Sets or clears an alias's routing.
fn set_routing(body: &mut Value, routing: Value) {
    match (routing, body.as_object_mut()) {
        (Value::Null, Some(map)) => {
            map.remove("RoutingConfig");
        }
        (routing, _) => body["RoutingConfig"] = routing,
    }
}

pub fn create_alias(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    ctx.function(&name)?;
    let alias = ctx
        .input
        .required("Name", "InvalidParameterValueException")?;
    if alias.chars().all(|c| c.is_ascii_digit()) || alias == "$LATEST" {
        return Err(invalid("An alias's name can't be a version"));
    }
    let version = ctx
        .input
        .required("FunctionVersion", "InvalidParameterValueException")?;
    check_version(ctx, &name, version)?;
    let mut body = json!({
        "AliasArn": alias_arn(ctx, &name, alias),
        "Name": alias,
        "FunctionVersion": version,
        "Description": ctx.input.text("Description").unwrap_or_default(),
        "RevisionId": revision(),
    });
    if let Some(routing) = routing(ctx, &name)? {
        set_routing(&mut body, routing);
    }
    if !records::add(
        ctx.db,
        &ctx.region,
        ALIAS,
        &format!("{name}:{alias}"),
        &body,
    )
    .map_err(internal)?
    {
        return Err(conflict(format!(
            "Alias already exists: {}",
            alias_arn(ctx, &name, alias)
        )));
    }
    Ok(body)
}

fn alias(ctx: &Ctx) -> Result<(String, String, Value), Fault> {
    let (name, _) = ctx.function_and_qualifier();
    ctx.function(&name)?;
    let alias = alias_name(ctx);
    let body = records::get(ctx.db, &ctx.region, ALIAS, &format!("{name}:{alias}"))
        .map_err(internal)?
        .ok_or_else(|| {
            not_found(format!(
                "Alias not found: {}",
                alias_arn(ctx, &name, &alias)
            ))
        })?;
    Ok((name, alias, body))
}

pub fn get_alias(ctx: &Ctx) -> Result<Value, Fault> {
    Ok(alias(ctx)?.2)
}

pub fn update_alias(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, alias, mut body) = alias(ctx)?;
    check_revision(&ctx.input, &body)?;
    if let Some(version) = ctx.input.text("FunctionVersion") {
        check_version(ctx, &name, version)?;
        body["FunctionVersion"] = json!(version);
    }
    if let Some(description) = ctx.input.text("Description") {
        body["Description"] = json!(description);
    }
    if let Some(routing) = routing(ctx, &name)? {
        set_routing(&mut body, routing);
    }
    body["RevisionId"] = json!(revision());
    records::put(
        ctx.db,
        &ctx.region,
        ALIAS,
        &format!("{name}:{alias}"),
        &body,
    )
    .map_err(internal)?;
    Ok(body)
}

pub fn delete_alias(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, alias, _) = alias(ctx)?;
    records::delete(ctx.db, &ctx.region, ALIAS, &format!("{name}:{alias}")).map_err(internal)?;
    records::delete(
        ctx.db,
        &ctx.region,
        records::URL,
        &format!("{name}:{alias}"),
    )
    .map_err(internal)?;
    Ok(json!({}))
}

pub fn list_aliases(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    ctx.function(&name)?;
    let version = ctx.param("FunctionVersion");
    let aliases: Vec<Value> = records::list(ctx.db, &ctx.region, ALIAS, &format!("{name}:"))
        .map_err(internal)?
        .into_iter()
        .map(|(_, a)| a)
        .filter(|a| version.is_none_or(|v| a["FunctionVersion"] == v))
        .collect();
    Ok(json!({ "Aliases": aliases }))
}

/// The version a request through an alias goes to, by the weights.
pub fn pick_version(alias: &Value) -> String {
    let main = alias["FunctionVersion"]
        .as_str()
        .unwrap_or("$LATEST")
        .to_owned();
    let Some(weights) = alias["RoutingConfig"]["AdditionalVersionWeights"].as_object() else {
        return main;
    };
    // A number from 0 to 1 that differs every time.
    let roll: String = crate::protocol::request_id()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(8)
        .collect();
    let mut roll = u32::from_str_radix(&roll, 16).unwrap_or(0) as f64 / f64::from(u32::MAX);
    for (version, weight) in weights {
        let weight = weight.as_f64().unwrap_or(0.0);
        if roll < weight {
            return version.clone();
        }
        roll -= weight;
    }
    main
}

/// Changes a function's `$LATEST` record without making it a new one
/// (its environments stay).
fn change(ctx: &Ctx, name: &str, edit: impl FnOnce(&mut Value)) -> Result<Value, Fault> {
    let mut config = ctx.function(name)?;
    edit(&mut config);
    records::put(ctx.db, &ctx.region, FUNCTION, name, &config).map_err(internal)?;
    Ok(config)
}

pub fn put_concurrency(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let reserved = ctx
        .input
        .number("ReservedConcurrentExecutions")
        .filter(|n| (0..=1000).contains(n))
        .ok_or_else(|| invalid("ReservedConcurrentExecutions must be between 0 and 1000"))?;
    change(ctx, &name, |c| c["_concurrency"] = json!(reserved))?;
    Ok(json!({ "ReservedConcurrentExecutions": reserved }))
}

pub fn get_concurrency(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let config = ctx.function(&name)?;
    Ok(match config["_concurrency"].as_u64() {
        Some(n) => json!({ "ReservedConcurrentExecutions": n }),
        None => json!({}),
    })
}

pub fn delete_concurrency(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    change(ctx, &name, |c| {
        if let Some(map) = c.as_object_mut() {
            map.remove("_concurrency");
        }
    })?;
    Ok(json!({}))
}

/// The policy's statements for a qualifier (`` for the function itself).
fn statements<'a>(config: &'a Value, qualifier: &str) -> Vec<&'a Value> {
    config["_policy"][qualifier]
        .as_array()
        .map(|s| s.iter().collect())
        .unwrap_or_default()
}

pub fn add_permission(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let qualifier = qualifier.unwrap_or_default();
    let input = &ctx.input;
    let sid = input.required("StatementId", "InvalidParameterValueException")?;
    let action = input.required("Action", "InvalidParameterValueException")?;
    let principal = input.required("Principal", "InvalidParameterValueException")?;
    let config = ctx.function(&name)?;
    check_revision(input, &config)?;
    if statements(&config, &qualifier)
        .iter()
        .any(|s| s["Sid"] == sid)
    {
        return Err(conflict(format!(
            "The statement id ({sid}) provided already exists. Please provide a new statement id, or remove the existing statement."
        )));
    }
    let resource = if qualifier.is_empty() {
        ctx.arn(&name)
    } else {
        format!("{}:{qualifier}", ctx.arn(&name))
    };
    let principal = if principal.contains('.') {
        json!({ "Service": principal })
    } else if principal == "*" {
        json!("*")
    } else {
        json!({ "AWS": principal })
    };
    let mut statement = json!({
        "Sid": sid,
        "Effect": "Allow",
        "Principal": principal,
        "Action": action,
        "Resource": resource,
    });
    let mut condition = Map::new();
    if let Some(arn) = input.text("SourceArn") {
        condition.insert("ArnLike".into(), json!({ "AWS:SourceArn": arn }));
    }
    if let Some(account) = input.text("SourceAccount") {
        condition.insert(
            "StringEquals".into(),
            json!({ "AWS:SourceAccount": account }),
        );
    }
    if let Some(auth) = input.text("FunctionUrlAuthType") {
        condition.insert(
            "StringEquals".into(),
            json!({ "lambda:FunctionUrlAuthType": auth }),
        );
    }
    if !condition.is_empty() {
        statement["Condition"] = Value::Object(condition);
    }
    let kept = statement.clone();
    change(ctx, &name, |c| {
        if !c["_policy"].is_object() {
            c["_policy"] = json!({});
        }
        let list = c["_policy"][&qualifier]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut list = list;
        list.push(kept);
        c["_policy"][&qualifier] = json!(list);
        c["RevisionId"] = json!(revision());
    })?;
    Ok(json!({ "Statement": statement.to_string() }))
}

pub fn get_policy(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let config = ctx.function(&name)?;
    let found = statements(&config, &qualifier.unwrap_or_default());
    if found.is_empty() {
        return Err(not_found("The resource you requested does not exist."));
    }
    let policy = json!({ "Version": "2012-10-17", "Id": "default", "Statement": found });
    Ok(json!({ "Policy": policy.to_string(), "RevisionId": config["RevisionId"] }))
}

pub fn remove_permission(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let qualifier = qualifier.unwrap_or_default();
    let sid = ctx.name(1).to_owned();
    let config = ctx.function(&name)?;
    if !statements(&config, &qualifier)
        .iter()
        .any(|s| s["Sid"] == sid.as_str())
    {
        return Err(not_found(format!(
            "Statement {sid} is not found in resource policy."
        )));
    }
    change(ctx, &name, |c| {
        if let Some(list) = c["_policy"][&qualifier].as_array_mut() {
            list.retain(|s| s["Sid"] != sid.as_str());
        }
        c["RevisionId"] = json!(revision());
    })?;
    Ok(json!({}))
}

/// The function a tag operation's ARN names.
fn tagged(ctx: &Ctx) -> Result<String, Fault> {
    let arn = ctx.name(0);
    if !arn.contains(":function:") {
        return Err(invalid(format!(
            "ferrocloud keeps tags on functions only, not {arn}"
        )));
    }
    let (name, _) = super::wire::function_name(arn);
    ctx.function(&name)?;
    Ok(name)
}

pub fn tag(ctx: &Ctx) -> Result<Value, Fault> {
    let name = tagged(ctx)?;
    let new = ctx.input.object("Tags").cloned().unwrap_or_default();
    change(ctx, &name, |c| {
        if !c["_tags"].is_object() {
            c["_tags"] = json!({});
        }
        for (k, v) in new {
            c["_tags"][k] = v;
        }
    })?;
    Ok(json!({}))
}

pub fn untag(ctx: &Ctx) -> Result<Value, Fault> {
    let name = tagged(ctx)?;
    let keys: Vec<String> = ctx
        .query
        .iter()
        .filter(|(k, _)| k == "tagKeys")
        .map(|(_, v)| v.clone())
        .collect();
    change(ctx, &name, |c| {
        if let Some(tags) = c["_tags"].as_object_mut() {
            keys.iter().for_each(|k| {
                tags.remove(k);
            });
        }
    })?;
    Ok(json!({}))
}

pub fn list_tags(ctx: &Ctx) -> Result<Value, Fault> {
    let name = tagged(ctx)?;
    let config = ctx.function(&name)?;
    Ok(json!({ "Tags": config["_tags"].as_object().cloned().unwrap_or_default() }))
}

/// What happens to a function's events at a qualifier: how many retries,
/// how old they may get, where results go.
pub fn event_config(config: &Value, qualifier: &str) -> Option<Value> {
    config["_eventConfig"]
        .get(qualifier)
        .filter(|v| v.is_object())
        .cloned()
}

fn event_config_out(ctx: &Ctx, name: &str, qualifier: &str, body: &Value) -> Value {
    let mut out = body.clone();
    out["FunctionArn"] = json!(format!("{}:{qualifier}", ctx.arn(name)));
    out
}

pub fn put_event_config(ctx: &Ctx, merge: bool) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let qualifier = qualifier.unwrap_or_else(|| "$LATEST".into());
    let config = ctx.function(&name)?;
    let mut body = if merge {
        event_config(&config, &qualifier).ok_or_else(|| {
            not_found(format!(
                "The function {}:{qualifier} doesn't have an EventInvokeConfig",
                ctx.arn(&name)
            ))
        })?
    } else {
        json!({ "DestinationConfig": { "OnSuccess": {}, "OnFailure": {} } })
    };
    if let Some(retries) = ctx.input.number("MaximumRetryAttempts") {
        if !(0..=2).contains(&retries) {
            return Err(invalid("MaximumRetryAttempts must be between 0 and 2"));
        }
        body["MaximumRetryAttempts"] = json!(retries);
    }
    if let Some(age) = ctx.input.number("MaximumEventAgeInSeconds") {
        if !(60..=21_600).contains(&age) {
            return Err(invalid(
                "MaximumEventAgeInSeconds must be between 60 and 21600",
            ));
        }
        body["MaximumEventAgeInSeconds"] = json!(age);
    }
    if let Some(destinations) = ctx.input.object("DestinationConfig") {
        for side in ["OnSuccess", "OnFailure"] {
            if let Some(target) = destinations.get(side) {
                body["DestinationConfig"][side] = target.clone();
            }
        }
    }
    body["LastModified"] = json!(ctx.now as f64 / 1000.0);
    let kept = body.clone();
    change(ctx, &name, |c| {
        if !c["_eventConfig"].is_object() {
            c["_eventConfig"] = json!({});
        }
        c["_eventConfig"][&qualifier] = kept;
    })?;
    Ok(event_config_out(ctx, &name, &qualifier, &body))
}

pub fn get_event_config(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, qualifier) = ctx.function_and_qualifier();
    let qualifier = qualifier.unwrap_or_else(|| "$LATEST".into());
    let config = ctx.function(&name)?;
    let body = event_config(&config, &qualifier).ok_or_else(|| {
        not_found(format!(
            "The function {}:{qualifier} doesn't have an EventInvokeConfig",
            ctx.arn(&name)
        ))
    })?;
    Ok(event_config_out(ctx, &name, &qualifier, &body))
}

pub fn delete_event_config(ctx: &Ctx) -> Result<Value, Fault> {
    get_event_config(ctx)?;
    let (name, qualifier) = ctx.function_and_qualifier();
    let qualifier = qualifier.unwrap_or_else(|| "$LATEST".into());
    change(ctx, &name, |c| {
        if let Some(map) = c["_eventConfig"].as_object_mut() {
            map.remove(&qualifier);
        }
    })?;
    Ok(json!({}))
}

pub fn list_event_configs(ctx: &Ctx) -> Result<Value, Fault> {
    let (name, _) = ctx.function_and_qualifier();
    let config = ctx.function(&name)?;
    let configs: Vec<Value> = config["_eventConfig"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(qualifier, body)| event_config_out(ctx, &name, qualifier, body))
        .collect();
    Ok(json!({ "FunctionEventInvokeConfigs": configs }))
}

pub fn account(ctx: &Ctx) -> Result<Value, Fault> {
    let functions = records::list(ctx.db, &ctx.region, FUNCTION, "").map_err(internal)?;
    let versions = records::list(ctx.db, &ctx.region, VERSION, "").map_err(internal)?;
    let size: u64 = functions
        .iter()
        .chain(&versions)
        .filter_map(|(_, c)| c["CodeSize"].as_u64())
        .sum();
    let reserved: u64 = functions
        .iter()
        .filter_map(|(_, c)| c["_concurrency"].as_u64())
        .sum();
    Ok(json!({
        "AccountLimit": {
            "TotalCodeSize": 80_530_636_800u64,
            "CodeSizeUnzipped": 262_144_000,
            "CodeSizeZipped": 52_428_800,
            "ConcurrentExecutions": 1000,
            "UnreservedConcurrentExecutions": 1000u64.saturating_sub(reserved),
        },
        "AccountUsage": {
            "TotalCodeSize": size,
            "FunctionCount": functions.len(),
        },
    }))
}
