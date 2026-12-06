//! Secrets themselves: creating, describing, listing, updating, deleting
//! and restoring them; their tags and resource policies.

use serde_json::{Map, Value, json};

use super::values::{add, stages_of, value_in};
use super::{
    CURRENT, Ctx, SPACE, arn, day, fault, find, invalid, live, marked_for_deletion, named,
    secret_id,
};
use crate::json_input::{Input, epoch, tags};
use crate::protocol::Fault;
use crate::secrets::records::{self, Entry};

/// How long a deleted secret can be restored, in days, unless asked.
const RECOVERY_DAYS: i64 = 30;
const DAY_MS: u64 = 86_400_000;

pub fn create(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = input.required("Name", "InvalidParameterException")?;
    if name.len() > 512
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_+=.@-".contains(c))
    {
        return Err(invalid(
            "Invalid name. Must be a valid name containing alphanumeric characters, or any of the following: -/_+=.@!",
        ));
    }
    let value = value_in(input)?;
    if let Some(existing) = records::find(ctx.store, SPACE, name, ctx.now).map_err(fault)? {
        if existing.goes_at.is_some() {
            return Err(Fault::bad_request(
                "InvalidRequestException",
                "You can't create this secret because a secret with this name is already scheduled for deletion.",
            ));
        }
        // The same request again (same token) gives the same answer.
        if let Some(token) = input.text("ClientRequestToken")
            && let Some(version) =
                records::version_by_id(ctx.store, SPACE, name, token).map_err(fault)?
            && value.as_ref().is_none_or(|v| *v == version.value)
        {
            let mut reply = named(&existing);
            reply["VersionId"] = json!(version.id);
            return Ok(reply);
        }
    }
    let details = json!({
        "arn": ctx.new_arn(name),
        "description": input.text("Description"),
        "kms_key_id": input.text("KmsKeyId"),
        "tags": tag_map(&tags(&input.objects("Tags"))),
    });
    let entry = records::create(ctx.store, SPACE, name, &details, ctx.now).map_err(fault)?;
    let mut reply = named(&entry);
    if let Some(value) = value {
        let version = add(
            ctx,
            &entry,
            value,
            input.text("ClientRequestToken"),
            vec![CURRENT.to_owned()],
        )?;
        reply["VersionId"] = json!(version.id);
    }
    Ok(reply)
}

fn tag_map(pairs: &[(String, String)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect::<Map<_, _>>(),
    )
}

/// Tags as the API gives them back: `[{"Key", "Value"}]`.
fn tag_list(entry: &Entry) -> Vec<Value> {
    entry.details["tags"]
        .as_object()
        .map(|tags| {
            tags.iter()
                .map(|(k, v)| json!({ "Key": k, "Value": v }))
                .collect()
        })
        .unwrap_or_default()
}

/// What `DescribeSecret` and `ListSecrets` say about a secret.
fn described(ctx: &Ctx, entry: &Entry) -> Result<Value, Fault> {
    let mut reply = named(entry);
    let details = &entry.details;
    for (field, key) in [("Description", "description"), ("KmsKeyId", "kms_key_id")] {
        if let Some(text) = details[key].as_str() {
            reply[field] = json!(text);
        }
    }
    reply["RotationEnabled"] = json!(false);
    reply["LastChangedDate"] = epoch(entry.changed);
    if let Some(accessed) = details["accessed"].as_u64() {
        reply["LastAccessedDate"] = day(accessed);
    }
    reply["CreatedDate"] = epoch(entry.created);
    if let Some(at) = entry.goes_at {
        reply["DeletedDate"] = epoch(at);
    }
    let tags = tag_list(entry);
    if !tags.is_empty() {
        reply["Tags"] = json!(tags);
    }
    reply["VersionIdsToStages"] = Value::Object(stages_of(ctx, entry)?);
    Ok(reply)
}

pub fn describe(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = find(ctx, secret_id(input)?)?;
    described(ctx, &entry)
}

/// Whether a secret passes one of `ListSecrets`' filters: any of its
/// values matches the start of the field (`!` in front turns it around).
fn passes(entry: &Entry, filter: &Map<String, Value>) -> bool {
    let key = filter.get("Key").and_then(Value::as_str).unwrap_or("all");
    let values: Vec<&str> = filter
        .get("Values")
        .and_then(Value::as_array)
        .map(|v| v.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let tags = entry.details["tags"].as_object();
    let fields: Vec<String> = match key {
        "name" => vec![entry.name.clone()],
        "description" => entry.details["description"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect(),
        "tag-key" => tags
            .map(|t| t.keys().cloned().collect())
            .unwrap_or_default(),
        "tag-value" => tags
            .map(|t| {
                t.values()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        _ => {
            let mut all = vec![entry.name.clone()];
            all.extend(entry.details["description"].as_str().map(str::to_owned));
            if let Some(tags) = tags {
                all.extend(tags.keys().cloned());
                all.extend(tags.values().filter_map(|v| v.as_str().map(str::to_owned)));
            }
            all
        }
    };
    values.iter().any(|value| match value.strip_prefix('!') {
        Some(not) => !fields.iter().any(|f| f.starts_with(not)),
        None => fields.iter().any(|f| f.starts_with(value)),
    })
}

/// The secrets that pass every filter, by name.
pub(super) fn matching(
    ctx: &Ctx,
    filters: &[&Map<String, Value>],
    with_deleted: bool,
) -> Result<Vec<Entry>, Fault> {
    Ok(records::list(ctx.store, SPACE, ctx.now)
        .map_err(fault)?
        .into_iter()
        .filter(|e| with_deleted || e.goes_at.is_none())
        .filter(|e| filters.iter().all(|f| passes(e, f)))
        .collect())
}

pub fn list(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let with_deleted = input.flag("IncludePlannedDeletion").unwrap_or(false);
    let all = matching(ctx, &input.objects("Filters"), with_deleted)?;
    let size = input.number("MaxResults").unwrap_or(100).clamp(1, 100) as usize;
    let start: usize = match input.text("NextToken") {
        Some(token) => token.parse().map_err(|_| {
            Fault::bad_request(
                "InvalidNextTokenException",
                "The NextToken value is invalid.",
            )
        })?,
        None => 0,
    };
    let page: Vec<Value> = all
        .iter()
        .skip(start)
        .take(size)
        .map(|e| described(ctx, e))
        .collect::<Result<_, _>>()?;
    let mut reply = json!({ "SecretList": page });
    if start + size < all.len() {
        reply["NextToken"] = json!((start + size).to_string());
    }
    Ok(reply)
}

pub fn update(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = live(ctx, secret_id(input)?)?;
    let mut details = entry.details.clone();
    let mut changed = false;
    for (field, key) in [("Description", "description"), ("KmsKeyId", "kms_key_id")] {
        if let Some(text) = input.text(field) {
            details[key] = json!(text);
            changed = true;
        }
    }
    if changed {
        records::set_details(ctx.store, SPACE, &entry.name, &details, ctx.now).map_err(fault)?;
    }
    let mut reply = named(&entry);
    if let Some(value) = value_in(input)? {
        let version = add(
            ctx,
            &entry,
            value,
            input.text("ClientRequestToken"),
            vec![CURRENT.to_owned()],
        )?;
        reply["VersionId"] = json!(version.id);
    }
    Ok(reply)
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = find(ctx, secret_id(input)?)?;
    let force = input.flag("ForceDeleteWithoutRecovery").unwrap_or(false);
    let days = input.number("RecoveryWindowInDays");
    if force && days.is_some() {
        return Err(invalid(
            "You can't use ForceDeleteWithoutRecovery in conjunction with RecoveryWindowInDays.",
        ));
    }
    let mut reply = named(&entry);
    if force {
        records::remove(ctx.store, SPACE, &entry.name).map_err(fault)?;
        reply["DeletionDate"] = epoch(ctx.now);
        return Ok(reply);
    }
    if entry.goes_at.is_some() {
        return Err(marked_for_deletion());
    }
    let days = days.unwrap_or(RECOVERY_DAYS);
    if !(7..=30).contains(&days) {
        return Err(invalid(
            "The RecoveryWindowInDays value must be between 7 and 30 days (inclusive).",
        ));
    }
    let at = ctx.now + days as u64 * DAY_MS;
    records::set_goes_at(ctx.store, SPACE, &entry.name, Some(at), ctx.now).map_err(fault)?;
    reply["DeletionDate"] = epoch(at);
    Ok(reply)
}

pub fn restore(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = find(ctx, secret_id(input)?)?;
    records::set_goes_at(ctx.store, SPACE, &entry.name, None, ctx.now).map_err(fault)?;
    Ok(named(&entry))
}

/// Changes what's kept about a secret with `change`.
fn change(ctx: &Ctx, input: &Input, change: impl FnOnce(&mut Value)) -> Result<Entry, Fault> {
    let entry = live(ctx, secret_id(input)?)?;
    let mut details = entry.details.clone();
    change(&mut details);
    records::set_details(ctx.store, SPACE, &entry.name, &details, ctx.now).map_err(fault)?;
    Ok(entry)
}

pub fn tag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let new = tags(&input.objects("Tags"));
    change(ctx, input, |details| {
        if !details["tags"].is_object() {
            details["tags"] = json!({});
        }
        for (key, value) in new {
            details["tags"][key] = json!(value);
        }
    })?;
    Ok(json!({}))
}

pub fn untag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let keys = input.texts("TagKeys");
    change(ctx, input, |details| {
        if let Some(tags) = details["tags"].as_object_mut() {
            for key in &keys {
                tags.remove(key);
            }
        }
    })?;
    Ok(json!({}))
}

pub fn get_policy(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = find(ctx, secret_id(input)?)?;
    let mut reply = named(&entry);
    if let Some(policy) = entry.details["policy"].as_str() {
        reply["ResourcePolicy"] = json!(policy);
    }
    Ok(reply)
}

pub fn put_policy(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let policy = input
        .required("ResourcePolicy", "InvalidParameterException")?
        .to_owned();
    if serde_json::from_str::<Value>(&policy).is_err() {
        return Err(Fault::bad_request(
            "MalformedPolicyDocumentException",
            "The resource policy isn't valid JSON.",
        ));
    }
    let entry = change(ctx, input, |details| details["policy"] = json!(policy))?;
    Ok(named(&entry))
}

pub fn delete_policy(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = change(ctx, input, |details| {
        if let Some(details) = details.as_object_mut() {
            details.remove("policy");
        }
    })?;
    Ok(json!({ "ARN": arn(&entry), "Name": entry.name }))
}
