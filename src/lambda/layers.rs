//! Layers: zip archives a function's environments get in `/opt`, each
//! publish a new version.

use serde_json::{Value, json};

use super::code;
use super::records::{self, LAYER};
use super::{Ctx, internal, invalid, not_found, object, timestamp};
use crate::ACCOUNT;
use crate::protocol::Fault;

fn layer_arn(ctx: &Ctx, name: &str) -> String {
    format!("arn:aws:lambda:{}:{ACCOUNT}:layer:{name}", ctx.region)
}

/// A layer's name from its name or ARN.
fn layer_name(text: &str) -> String {
    match text.split_once(":layer:") {
        Some((_, rest)) => rest.split(':').next().unwrap_or(rest).to_owned(),
        None => text.to_owned(),
    }
}

/// The layer version an ARN names (`…:layer:name:3`): its size, and its
/// code's digest.
pub fn find_version(ctx: &Ctx, arn: &str) -> Result<(u64, String), Fault> {
    let body = version_of_arn(ctx, arn)?;
    Ok((
        body["Content"]["CodeSize"].as_u64().unwrap_or(0),
        body["_code"].as_str().unwrap_or_default().to_owned(),
    ))
}

fn version_of_arn(ctx: &Ctx, arn: &str) -> Result<Value, Fault> {
    let rest = arn
        .split_once(":layer:")
        .map(|(_, r)| r)
        .ok_or_else(|| invalid(format!("{arn} isn't a layer version's ARN")))?;
    let (name, version) = rest
        .rsplit_once(':')
        .ok_or_else(|| invalid(format!("{arn} isn't a layer version's ARN")))?;
    records::get(ctx.db, &ctx.region, LAYER, &format!("{name}:{version}"))
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("Layer version {arn} does not exist.")))
}

fn versions_of(ctx: &Ctx, name: &str) -> Result<Vec<(u64, Value)>, Fault> {
    let mut found: Vec<(u64, Value)> =
        records::list(ctx.db, &ctx.region, LAYER, &format!("{name}:"))
            .map_err(internal)?
            .into_iter()
            .filter_map(|(id, v)| Some((id.rsplit_once(':')?.1.parse().ok()?, v)))
            .collect();
    found.sort_by_key(|(n, _)| *n);
    Ok(found)
}

/// A version as lists give it: without where its code is.
fn listed(body: &Value) -> Value {
    let mut out = records::public(body);
    if let Some(map) = out.as_object_mut() {
        map.remove("Content");
        map.remove("LayerArn");
    }
    out
}

pub fn publish(ctx: &Ctx) -> Result<Value, Fault> {
    let name = layer_name(ctx.name(0));
    let valid = (1..=140).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(invalid(format!("{name} isn't a layer's name")));
    }
    let content = object(&ctx.input, "Content");
    let bytes = code::zip_from(ctx.store, &content)?
        .ok_or_else(|| invalid("Content is required: ZipFile, or S3Bucket and S3Key"))?;
    let kept = code::keep(ctx.store, &bytes)?;
    let number = versions_of(ctx, &name)?.last().map_or(1, |(n, _)| n + 1);
    let arn = layer_arn(ctx, &name);
    let host = if ctx.host.is_empty() {
        format!("localhost:{}", crate::server::port())
    } else {
        ctx.host.clone()
    };
    let mut body = json!({
        "Content": {
            "Location": format!("http://{host}/_ferrocloud/lambda/code/{}.zip", kept.hex),
            "CodeSha256": kept.sha256,
            "CodeSize": kept.size,
        },
        "LayerArn": arn,
        "LayerVersionArn": format!("{arn}:{number}"),
        "Description": ctx.input.text("Description").unwrap_or_default(),
        "CreatedDate": timestamp(ctx.now),
        "Version": number,
        "_code": kept.hex,
    });
    for field in ["CompatibleRuntimes", "CompatibleArchitectures"] {
        if let Some(list) = ctx.input.value(field) {
            body[field] = list.clone();
        }
    }
    if let Some(licence) = ctx.input.text("LicenseInfo") {
        body["LicenseInfo"] = json!(licence);
    }
    records::put(
        ctx.db,
        &ctx.region,
        LAYER,
        &format!("{name}:{number}"),
        &body,
    )
    .map_err(internal)?;
    Ok(records::public(&body))
}

pub fn get(ctx: &Ctx) -> Result<Value, Fault> {
    let name = layer_name(ctx.name(0));
    let arn = format!("{}:{}", layer_arn(ctx, &name), ctx.name(1));
    Ok(records::public(&version_of_arn(ctx, &arn)?))
}

pub fn get_by_arn(ctx: &Ctx) -> Result<Value, Fault> {
    let arn = ctx.param("Arn").ok_or_else(|| invalid("Arn is required"))?;
    Ok(records::public(&version_of_arn(ctx, arn)?))
}

pub fn versions(ctx: &Ctx) -> Result<Value, Fault> {
    let name = layer_name(ctx.name(0));
    let runtime = ctx.param("CompatibleRuntime");
    let mut found: Vec<Value> = versions_of(ctx, &name)?
        .into_iter()
        .rev()
        .map(|(_, v)| v)
        .filter(|v| {
            runtime.is_none_or(|r| {
                v["CompatibleRuntimes"]
                    .as_array()
                    .is_some_and(|rs| rs.iter().any(|x| x == r))
            })
        })
        .map(|v| listed(&v))
        .collect();
    found.truncate(50);
    Ok(json!({ "LayerVersions": found }))
}

pub fn list(ctx: &Ctx) -> Result<Value, Fault> {
    let mut newest: Vec<(String, Value)> = Vec::new();
    for (id, body) in records::list(ctx.db, &ctx.region, LAYER, "").map_err(internal)? {
        let name = id
            .rsplit_once(':')
            .map_or(id.as_str(), |(n, _)| n)
            .to_owned();
        let number = body["Version"].as_u64().unwrap_or(0);
        match newest.iter_mut().find(|(n, _)| *n == name) {
            Some((_, kept)) if kept["Version"].as_u64().unwrap_or(0) < number => *kept = body,
            Some(_) => {}
            None => newest.push((name, body)),
        }
    }
    let layers: Vec<Value> = newest
        .iter()
        .map(|(name, body)| {
            json!({
                "LayerName": name,
                "LayerArn": layer_arn(ctx, name),
                "LatestMatchingVersion": listed(body),
            })
        })
        .collect();
    Ok(json!({ "Layers": layers }))
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let name = layer_name(ctx.name(0));
    // Deleting one that isn't there is fine, as AWS has it.
    records::delete(
        ctx.db,
        &ctx.region,
        LAYER,
        &format!("{name}:{}", ctx.name(1)),
    )
    .map_err(internal)?;
    Ok(json!({}))
}
