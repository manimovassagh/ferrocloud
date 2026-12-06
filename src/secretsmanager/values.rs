//! A secret's values: getting and putting them, its versions, and moving
//! staging labels between them.

use serde_json::{Map, Value, json};

use super::{CURRENT, Ctx, PREVIOUS, SPACE, fault, find, invalid, live, named, secret_id};
use crate::base64;
use crate::json_input::{Input, epoch};
use crate::protocol::Fault;
use crate::secrets::records::{self, Entry, NewVersion, Secret, Version};

/// The value a request carries in `SecretString` or `SecretBinary`.
pub(super) fn value_in(input: &Input) -> Result<Option<Secret>, Fault> {
    match (input.text("SecretString"), input.text("SecretBinary")) {
        (Some(_), Some(_)) => Err(invalid(
            "You can't specify both a binary secret value and a string secret value in the same secret.",
        )),
        (Some(text), None) => Ok(Some(Secret::Text(text.to_owned()))),
        (None, Some(encoded)) => base64::decode(encoded)
            .map(|bytes| Some(Secret::Bytes(bytes)))
            .ok_or_else(|| invalid("SecretBinary isn't valid base64")),
        (None, None) => Ok(None),
    }
}

/// Adds a version with `value`, with the ID the caller chose
/// (`ClientRequestToken`) or a new one, and gives it `stages`. When it
/// takes `AWSCURRENT`, the version that had it becomes `AWSPREVIOUS`.
/// The same token and value again changes nothing.
pub(super) fn add(
    ctx: &Ctx,
    entry: &Entry,
    value: Secret,
    token: Option<&str>,
    stages: Vec<String>,
) -> Result<Version, Fault> {
    if let Some(token) = token
        && let Some(existing) =
            records::version_by_id(ctx.store, SPACE, &entry.name, token).map_err(fault)?
    {
        if existing.value == value {
            return Ok(existing);
        }
        return Err(Fault::bad_request(
            "ResourceExistsException",
            "You can't modify an existing version, you can only create a new version.",
        ));
    }
    let id = token
        .map(str::to_owned)
        .unwrap_or_else(crate::protocol::request_id);
    let new = NewVersion {
        id: Some(id.clone()),
        value,
        labels: Vec::new(),
        details: json!({}),
    };
    records::add_version(ctx.store, SPACE, &entry.name, new, ctx.now).map_err(fault)?;
    restage(ctx, entry, &id, &stages, &[])?;
    records::version_by_id(ctx.store, SPACE, &entry.name, &id)
        .map_err(fault)?
        .ok_or_else(|| Fault::internal("the new version is missing"))
}

/// Moves `add` onto version `id` and takes `remove` off it, keeping
/// `AWSPREVIOUS` on the version `AWSCURRENT` came from.
fn restage(
    ctx: &Ctx,
    entry: &Entry,
    id: &str,
    add: &[String],
    remove: &[String],
) -> Result<(), Fault> {
    let moved = records::relabel(ctx.store, SPACE, &entry.name, id, add, remove).map_err(fault)?;
    if let Some((_, from)) = moved.iter().find(|(label, _)| label == CURRENT) {
        records::relabel(
            ctx.store,
            SPACE,
            &entry.name,
            from,
            &[PREVIOUS.to_owned()],
            &[],
        )
        .map_err(fault)?;
    }
    Ok(())
}

/// Every version that has a stage, as `{id: [stages]}`.
pub(super) fn stages_of(ctx: &Ctx, entry: &Entry) -> Result<Map<String, Value>, Fault> {
    Ok(records::versions(ctx.store, SPACE, &entry.name)
        .map_err(fault)?
        .into_iter()
        .filter(|v| !v.labels.is_empty())
        .map(|v| (v.id, json!(v.labels)))
        .collect())
}

/// The version a request names by `VersionId` or `VersionStage`;
/// `AWSCURRENT` when it names neither.
fn chosen(ctx: &Ctx, entry: &Entry, input: &Input) -> Result<Version, Fault> {
    let version = match (input.text("VersionId"), input.text("VersionStage")) {
        (Some(id), stage) => {
            let found = records::version_by_id(ctx.store, SPACE, &entry.name, id).map_err(fault)?;
            found.filter(|v| stage.is_none_or(|s| v.labels.iter().any(|l| l == s)))
        }
        (None, stage) => {
            records::version_by_label(ctx.store, SPACE, &entry.name, stage.unwrap_or(CURRENT))
                .map_err(fault)?
        }
    };
    version.ok_or_else(|| {
        Fault::bad_request(
            "ResourceNotFoundException",
            format!(
                "Secrets Manager can't find the specified secret value for {}",
                match input.text("VersionId") {
                    Some(id) => format!("VersionId: {id}"),
                    None => format!(
                        "staging label: {}",
                        input.text("VersionStage").unwrap_or(CURRENT)
                    ),
                }
            ),
        )
    })
}

/// A version's value as `GetSecretValue` gives it.
fn value_reply(entry: &Entry, version: &Version) -> Value {
    let mut reply = named(entry);
    reply["VersionId"] = json!(version.id);
    reply["VersionStages"] = json!(version.labels);
    reply["CreatedDate"] = epoch(version.created);
    match &version.value {
        Secret::Text(text) => reply["SecretString"] = json!(text),
        Secret::Bytes(bytes) => reply["SecretBinary"] = json!(base64::encode(bytes)),
    }
    reply
}

/// Notes the day it was last read, as AWS does.
fn accessed(ctx: &Ctx, entry: &Entry) -> Result<(), Fault> {
    let mut details = entry.details.clone();
    details["accessed"] = json!(ctx.now);
    // Not a change to the secret: its changed date stays.
    records::set_details(ctx.store, SPACE, &entry.name, &details, entry.changed).map_err(fault)
}

pub fn get(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = live(ctx, secret_id(input)?)?;
    let version = chosen(ctx, &entry, input)?;
    accessed(ctx, &entry)?;
    Ok(value_reply(&entry, &version))
}

/// Up to 20 secrets' current values at once, by ID or by filters. Those
/// that can't be read are listed in `Errors`, not failed on.
pub fn batch_get(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let ids = input.texts("SecretIdList");
    let filters = input.objects("Filters");
    if !ids.is_empty() && !filters.is_empty() {
        return Err(invalid(
            "Either 'SecretIdList' or 'Filters' must be provided, not both.",
        ));
    }
    let ids: Vec<String> = if ids.is_empty() {
        super::secrets::matching(ctx, &filters, false)?
            .into_iter()
            .map(|e| e.name)
            .collect()
    } else {
        ids
    };
    if ids.len() > 20 {
        return Err(invalid("SecretIdList can name at most 20 secrets."));
    }
    let mut values = Vec::new();
    let mut errors = Vec::new();
    for id in ids {
        let got = live(ctx, &id).and_then(|entry| {
            let version = chosen(ctx, &entry, &Input::empty())?;
            accessed(ctx, &entry)?;
            Ok(value_reply(&entry, &version))
        });
        match got {
            Ok(value) => values.push(value),
            Err(fault) => errors.push(json!({
                "SecretId": id,
                "ErrorCode": fault.code,
                "Message": fault.message,
            })),
        }
    }
    Ok(json!({ "SecretValues": values, "Errors": errors }))
}

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = live(ctx, secret_id(input)?)?;
    let value = value_in(input)?
        .ok_or_else(|| invalid("You must provide either SecretString or SecretBinary."))?;
    let mut stages = input.texts("VersionStages");
    if stages.is_empty() {
        stages.push(CURRENT.to_owned());
    }
    let version = add(ctx, &entry, value, input.text("ClientRequestToken"), stages)?;
    let mut reply = named(&entry);
    reply["VersionId"] = json!(version.id);
    reply["VersionStages"] = json!(
        records::version_by_id(ctx.store, SPACE, &entry.name, &version.id)
            .map_err(fault)?
            .map(|v| v.labels)
            .unwrap_or_default()
    );
    Ok(reply)
}

pub fn list_versions(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = find(ctx, secret_id(input)?)?;
    let deprecated = input.flag("IncludeDeprecated").unwrap_or(false);
    let versions: Vec<Value> = records::versions(ctx.store, SPACE, &entry.name)
        .map_err(fault)?
        .into_iter()
        .filter(|v| deprecated || !v.labels.is_empty())
        .map(|v| {
            json!({
                "VersionId": v.id,
                "VersionStages": v.labels,
                "CreatedDate": epoch(v.created),
            })
        })
        .collect();
    let mut reply = named(&entry);
    reply["Versions"] = json!(versions);
    Ok(reply)
}

/// `UpdateSecretVersionStage`: moves a stage to another version, takes it
/// off one, or both.
pub fn move_stage(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = live(ctx, secret_id(input)?)?;
    let stage = input
        .required("VersionStage", "InvalidParameterException")?
        .to_owned();
    let to = input.text("MoveToVersionId");
    let from = input.text("RemoveFromVersionId");
    if let Some(from) = from {
        let holder =
            records::version_by_label(ctx.store, SPACE, &entry.name, &stage).map_err(fault)?;
        if holder.is_none_or(|v| v.id != from) {
            return Err(invalid(format!(
                "The parameter RemoveFromVersionId can't be {from}: the staging label {stage} isn't on that version."
            )));
        }
    }
    match (to, from) {
        (Some(to), _) => stage_onto(ctx, &entry, to, &stage)?,
        (None, Some(from)) => {
            if stage == CURRENT {
                return Err(invalid(
                    "You can only move staging label AWSCURRENT to a different secret version. It can't be completely removed.",
                ));
            }
            records::relabel(ctx.store, SPACE, &entry.name, from, &[], &[stage]).map_err(fault)?;
        }
        (None, None) => {
            return Err(invalid(
                "You must specify MoveToVersionId, RemoveFromVersionId, or both.",
            ));
        }
    }
    Ok(named(&entry))
}

fn stage_onto(ctx: &Ctx, entry: &Entry, id: &str, stage: &str) -> Result<(), Fault> {
    restage(ctx, entry, id, &[stage.to_owned()], &[])
}
