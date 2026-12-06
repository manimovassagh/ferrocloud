//! Tags on parameters, through SSM's resource-tagging operations.

use serde_json::{Value, json};

use super::{Ctx, SPACE, fault, invalid};
use crate::json_input::{Input, tags};
use crate::protocol::Fault;
use crate::secrets::records::{self, Entry};

/// The parameter a tagging request is about. Only parameters are kept,
/// so other resource types are refused.
fn parameter(ctx: &Ctx, input: &Input) -> Result<Entry, Fault> {
    let kind = input.required("ResourceType", "ValidationException")?;
    if kind != "Parameter" {
        return Err(Fault::bad_request(
            "InvalidResourceType",
            format!("ferrocloud's Systems Manager keeps tags on parameters only, not on {kind}."),
        ));
    }
    let id = input.required("ResourceId", "ValidationException")?;
    records::find(ctx.store, SPACE, id, ctx.now)
        .map_err(fault)?
        .ok_or_else(|| Fault::bad_request("InvalidResourceId", "The resource ID isn't valid. Verify that you entered the correct ID and try again."))
}

fn save(ctx: &Ctx, entry: &Entry, details: &Value) -> Result<(), Fault> {
    // Tags aren't a change to the value: its dates stay.
    records::set_details(ctx.store, SPACE, &entry.name, details, entry.changed).map_err(fault)
}

pub fn add(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = parameter(ctx, input)?;
    let new = tags(&input.objects("Tags"));
    if new.is_empty() {
        return Err(invalid("Tags must have at least one tag."));
    }
    let mut details = entry.details.clone();
    if !details["tags"].is_object() {
        details["tags"] = json!({});
    }
    for (key, value) in new {
        details["tags"][key] = json!(value);
    }
    save(ctx, &entry, &details)?;
    Ok(json!({}))
}

pub fn remove(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = parameter(ctx, input)?;
    let mut details = entry.details.clone();
    if let Some(tags) = details["tags"].as_object_mut() {
        for key in input.texts("TagKeys") {
            tags.remove(&key);
        }
    }
    save(ctx, &entry, &details)?;
    Ok(json!({}))
}

pub fn list(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let entry = parameter(ctx, input)?;
    let list: Vec<Value> = entry.details["tags"]
        .as_object()
        .map(|tags| {
            tags.iter()
                .map(|(k, v)| json!({ "Key": k, "Value": v }))
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({ "TagList": list }))
}
