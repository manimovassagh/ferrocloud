//! Parameters: putting, getting (one, many, by path), deleting and
//! describing them.

use serde_json::{Map, Value, json};

use super::{
    Ctx, SPACE, USER, fault, invalid, name_in, not_found, parameter, selected, version_of,
};
use crate::json_input::{Input, epoch, tags};
use crate::protocol::Fault;
use crate::secrets::records::{self, Entry, NewVersion, Secret, Version};

const TYPES: &[&str] = &["String", "StringList", "SecureString"];

/// Whether a name is one SSM accepts: letters, digits and `_.-/`, a path
/// starting with `/`, and not under `aws` or `ssm`.
fn check_name(name: &str) -> Result<(), Fault> {
    let bare = name.trim_start_matches('/').to_ascii_lowercase();
    if bare.starts_with("aws") || bare.starts_with("ssm") {
        return Err(invalid(
            "Parameter name: can't be prefixed with \"aws\" or \"ssm\" (case-insensitive).",
        ));
    }
    if name.len() > 2048
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-/".contains(c))
    {
        return Err(invalid(format!(
            "Parameter name {name} isn't valid: use only letters, numbers and _.-/"
        )));
    }
    if name.contains('/') && !name.starts_with('/') {
        return Err(invalid("Parameter name must be a fully qualified name."));
    }
    Ok(())
}

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = name_in(input)?;
    check_name(name)?;
    let value = input
        .text("Value")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid("Value is required and can't be empty."))?;
    let overwrite = input.flag("Overwrite").unwrap_or(false);
    let new_tags = tags(&input.objects("Tags"));
    if overwrite && !new_tags.is_empty() {
        return Err(invalid(
            "Invalid request: tags and overwrite can't be used together. To create a parameter with tags, please remove overwrite flag. To update tags for an existing parameter, please use AddTagsToResource or RemoveTagsFromResource.",
        ));
    }
    let existing = records::find(ctx.store, SPACE, name, ctx.now).map_err(fault)?;
    let previous = match &existing {
        Some(_) if !overwrite => return Err(fault(records::Problem::Exists(name.to_owned()))),
        Some(entry) => records::versions(ctx.store, SPACE, &entry.name)
            .map_err(fault)?
            .into_iter()
            .next(),
        None => None,
    };
    let kept = |field: &str| previous.as_ref().map(|v| v.details[field].clone());
    let kind = match input.text("Type") {
        Some(kind) if TYPES.contains(&kind) => json!(kind),
        Some(kind) => {
            return Err(invalid(format!(
                "1 validation error detected: Value '{kind}' at 'type' failed to satisfy constraint: Member must satisfy enum value set: [SecureString, StringList, String]"
            )));
        }
        None => kept("type").unwrap_or(json!("String")),
    };
    let key_id = match input.text("KeyId") {
        Some(key) => json!(key),
        None if kind == "SecureString" => kept("key_id")
            .filter(|k| !k.is_null())
            .unwrap_or(json!("alias/aws/ssm")),
        None => Value::Null,
    };
    let text_or_kept = |field: &str, key: &str, default: Value| match input.text(field) {
        Some(text) => json!(text),
        None => kept(key).unwrap_or(default),
    };
    let details = json!({
        "type": kind,
        "key_id": key_id,
        "description": text_or_kept("Description", "description", Value::Null),
        "allowed_pattern": text_or_kept("AllowedPattern", "allowed_pattern", Value::Null),
        "tier": text_or_kept("Tier", "tier", json!("Standard")),
        "data_type": text_or_kept("DataType", "data_type", json!("text")),
        "user": USER,
    });
    if existing.is_none() {
        let tag_map: Map<String, Value> =
            new_tags.into_iter().map(|(k, v)| (k, json!(v))).collect();
        records::create(ctx.store, SPACE, name, &json!({ "tags": tag_map }), ctx.now)
            .map_err(fault)?;
    }
    let new = NewVersion {
        id: None,
        value: Secret::Text(value.to_owned()),
        labels: Vec::new(),
        details: details.clone(),
    };
    let version = records::add_version(ctx.store, SPACE, name, new, ctx.now).map_err(fault)?;
    let tier = details["tier"].as_str().unwrap_or("Standard");
    Ok(json!({ "Version": version.number, "Tier": tier }))
}

/// The parameter a name (with its selector) asks for, and its version.
fn read(ctx: &Ctx, asked: &str) -> Result<(Entry, Version, Option<String>), Fault> {
    let (name, selector) = selected(asked);
    let entry = records::find(ctx.store, SPACE, name, ctx.now)
        .map_err(fault)?
        .ok_or_else(|| not_found(name))?;
    let version = version_of(ctx, name, selector)?;
    Ok((entry, version, selector.map(str::to_owned)))
}

/// One of AWS's public parameters (`/aws/service/…`), as it gives them:
/// the newest AMI of an operating system, from EC2's images.
fn public(ctx: &Ctx, name: &str) -> Option<Value> {
    let image = crate::ec2::images::public_parameter(name)?;
    Some(json!({
        "Name": name,
        "Type": "String",
        "Value": image,
        "Version": 1,
        "LastModifiedDate": 1_700_000_000,
        "ARN": format!("arn:aws:ssm:{}::parameter{name}", ctx.region),
        "DataType": "text",
    }))
}

pub fn get(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let decrypt = input.flag("WithDecryption").unwrap_or(false);
    if let Some(found) = public(ctx, name_in(input)?) {
        return Ok(json!({ "Parameter": found }));
    }
    let (entry, version, selector) = read(ctx, name_in(input)?)?;
    Ok(json!({ "Parameter": parameter(ctx, &entry, &version, selector.as_deref(), decrypt) }))
}

pub fn get_many(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let decrypt = input.flag("WithDecryption").unwrap_or(false);
    let names = input.texts("Names");
    if names.is_empty() || names.len() > 10 {
        return Err(invalid("Names must name between 1 and 10 parameters."));
    }
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for asked in names {
        if let Some(public) = public(ctx, &asked) {
            found.push(public);
            continue;
        }
        match read(ctx, &asked) {
            Ok((entry, version, selector)) => {
                found.push(parameter(
                    ctx,
                    &entry,
                    &version,
                    selector.as_deref(),
                    decrypt,
                ));
            }
            Err(_) => missing.push(asked),
        }
    }
    Ok(json!({ "Parameters": found, "InvalidParameters": missing }))
}

/// Whether `name` is under `path`: anywhere below it, or right in it.
fn under(name: &str, path: &str, recursive: bool) -> bool {
    let path = path.trim_end_matches('/');
    let Some(rest) = name.strip_prefix(path).and_then(|r| r.strip_prefix('/')) else {
        // The root path also holds names without a leading `/`.
        return path.is_empty() && !name.starts_with('/') && (recursive || !name.contains('/'));
    };
    !rest.is_empty() && (recursive || !rest.contains('/'))
}

/// A page of `items` from `NextToken`, and the token for the next.
fn page<T>(
    items: Vec<T>,
    input: &Input,
    max: i64,
    default: i64,
) -> Result<(Vec<T>, Option<String>), Fault> {
    let size = input.number("MaxResults").unwrap_or(default);
    if !(1..=max).contains(&size) {
        return Err(invalid(format!("MaxResults must be between 1 and {max}.")));
    }
    let start: usize = match input.text("NextToken") {
        Some(token) => token.parse().map_err(|_| {
            Fault::bad_request("InvalidNextToken", "The specified token isn't valid.")
        })?,
        None => 0,
    };
    let size = size as usize;
    let more = start + size < items.len();
    let page = items.into_iter().skip(start).take(size).collect();
    Ok((page, more.then(|| (start + size).to_string())))
}

pub fn by_path(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let path = input.required("Path", "ValidationException")?;
    if !path.starts_with('/') {
        return Err(invalid(
            "The parameter path must begin with a forward slash (/).",
        ));
    }
    let recursive = input.flag("Recursive").unwrap_or(false);
    let decrypt = input.flag("WithDecryption").unwrap_or(false);
    let filters = input.objects("ParameterFilters");
    let mut found: Vec<Value> = crate::ec2::images::PUBLIC_PARAMETERS
        .iter()
        .filter(|name| under(name, path, recursive))
        .filter_map(|name| public(ctx, name))
        .collect();
    for entry in records::list(ctx.store, SPACE, ctx.now).map_err(fault)? {
        if !under(&entry.name, path, recursive) {
            continue;
        }
        let Some(version) = latest(ctx, &entry)? else {
            continue;
        };
        if filters.iter().all(|f| passes(&entry, &version, f)) {
            found.push(parameter(ctx, &entry, &version, None, decrypt));
        }
    }
    let (parameters, next) = page(found, input, 10, 10)?;
    let mut reply = json!({ "Parameters": parameters });
    if let Some(next) = next {
        reply["NextToken"] = json!(next);
    }
    Ok(reply)
}

fn latest(ctx: &Ctx, entry: &Entry) -> Result<Option<Version>, Fault> {
    Ok(records::versions(ctx.store, SPACE, &entry.name)
        .map_err(fault)?
        .into_iter()
        .next())
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = name_in(input)?;
    records::remove(ctx.store, SPACE, name).map_err(fault)?;
    Ok(json!({}))
}

pub fn delete_many(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let names = input.texts("Names");
    if names.is_empty() || names.len() > 10 {
        return Err(invalid("Names must name between 1 and 10 parameters."));
    }
    let (mut deleted, mut missing) = (Vec::new(), Vec::new());
    for name in names {
        match records::remove(ctx.store, SPACE, &name) {
            Ok(()) => deleted.push(name),
            Err(_) => missing.push(name),
        }
    }
    Ok(json!({ "DeletedParameters": deleted, "InvalidParameters": missing }))
}

/// Whether a parameter passes one of `DescribeParameters`' (or
/// `GetParametersByPath`'s) filters.
fn passes(entry: &Entry, version: &Version, filter: &Map<String, Value>) -> bool {
    let key = filter
        .get("Key")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let option = filter
        .get("Option")
        .and_then(Value::as_str)
        .unwrap_or("Equals");
    let values: Vec<&str> = filter
        .get("Values")
        .and_then(Value::as_array)
        .map(|v| v.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let compare = |field: &str| {
        values.iter().any(|value| match option {
            "BeginsWith" => field.starts_with(value),
            "Contains" => field.contains(value),
            _ => field == *value,
        })
    };
    let detail = |name: &str| {
        version.details[name]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    if let Some(tag) = key.strip_prefix("tag:") {
        let value = entry.details["tags"][tag].as_str();
        return value.is_some_and(|v| values.is_empty() || compare(v));
    }
    match key {
        "Name" => compare(&entry.name),
        "Type" => compare(&detail("type")),
        "KeyId" => compare(&detail("key_id")),
        "Tier" => compare(&detail("tier")),
        "DataType" => compare(&detail("data_type")),
        "Label" => version.labels.iter().any(|l| compare(l)),
        "Path" => values
            .iter()
            .any(|path| under(&entry.name, path, option == "Recursive")),
        _ => true,
    }
}

/// What `DescribeParameters` says about a parameter: everything but its
/// value.
fn described(ctx: &Ctx, entry: &Entry, version: &Version) -> Value {
    let mut reply = json!({
        "Name": entry.name,
        "ARN": ctx.arn(&entry.name),
        "Type": version.details["type"],
        "LastModifiedDate": epoch(version.created),
        "LastModifiedUser": version.details["user"],
        "Version": version.number,
        "Tier": version.details["tier"],
        "Policies": [],
        "DataType": version.details["data_type"],
    });
    for (field, key) in [
        ("KeyId", "key_id"),
        ("Description", "description"),
        ("AllowedPattern", "allowed_pattern"),
    ] {
        if let Some(text) = version.details[key].as_str() {
            reply[field] = json!(text);
        }
    }
    reply
}

pub fn describe(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let mut filters: Vec<Map<String, Value>> = input
        .objects("ParameterFilters")
        .into_iter()
        .cloned()
        .collect();
    // The older `Filters`: names by their start, the rest exactly.
    for old in input.objects("Filters") {
        let mut filter = old.clone();
        let option = if old.get("Key").and_then(Value::as_str) == Some("Name") {
            "BeginsWith"
        } else {
            "Equals"
        };
        filter.insert("Option".into(), json!(option));
        filters.push(filter);
    }
    let mut found = Vec::new();
    for entry in records::list(ctx.store, SPACE, ctx.now).map_err(fault)? {
        let Some(version) = latest(ctx, &entry)? else {
            continue;
        };
        if filters.iter().all(|f| passes(&entry, &version, f)) {
            found.push(described(ctx, &entry, &version));
        }
    }
    let (parameters, next) = page(found, input, 50, 50)?;
    let mut reply = json!({ "Parameters": parameters });
    if let Some(next) = next {
        reply["NextToken"] = json!(next);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_a_path_holds() {
        assert!(under("/app/db/url", "/app", true));
        assert!(!under("/app/db/url", "/app", false));
        assert!(under("/app/name", "/app", false));
        assert!(under("/app/name", "/app/", false));
        assert!(!under("/application", "/app", true));
        assert!(!under("/app", "/app", true));
        assert!(under("/top", "/", false));
        assert!(under("plain", "/", false));
        assert!(!under("/a/b", "/", false));
    }

    #[test]
    fn checks_names() {
        assert!(check_name("/app/db.url_1-x").is_ok());
        assert!(check_name("plain").is_ok());
        assert!(check_name("app/db").is_err());
        assert!(check_name("/aws/x").is_err());
        assert!(check_name("SSMthing").is_err());
        assert!(check_name("/has space").is_err());
    }
}
