//! Tags on any EC2 resource, by its ID.

use serde_json::{Value, json};

use super::{Ctx, KINDS, Kind, done, filters, page, records};
use crate::protocol::Fault;

/// The kind of resource an ID names, from its prefix.
fn kind_of(id: &str) -> Result<&'static Kind, Fault> {
    records::kind_of(id)
        .and_then(|name| KINDS.iter().copied().find(|k| k.name == name))
        .ok_or_else(|| Fault::bad_request("InvalidID", format!("The ID '{id}' is not valid")))
}

fn ids(ctx: &Ctx) -> Result<Vec<String>, Fault> {
    let ids = ctx.fields.values("ResourceId");
    if ids.is_empty() {
        return Err(Fault::bad_request(
            "MissingParameter",
            "The request must contain the parameter resourceIdSet",
        ));
    }
    Ok(ids)
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let tags = ctx.fields.tags("Tag");
    // Every resource is checked before any is changed.
    let mut resources = Vec::new();
    for id in ids(ctx)? {
        let kind = kind_of(&id)?;
        resources.push((id.clone(), ctx.find(kind, &id)?));
    }
    for (id, mut resource) in resources {
        let mut set = resource["tagSet"].as_array().cloned().unwrap_or_default();
        for (key, value) in &tags {
            match set.iter_mut().find(|t| t["key"] == key.as_str()) {
                Some(tag) => tag["value"] = json!(value),
                None => set.push(json!({"key": key, "value": value})),
            }
        }
        resource["tagSet"] = json!(set);
        ctx.put(&id, &resource)?;
    }
    Ok(done())
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let asked: Vec<(String, Option<String>)> = ctx
        .fields
        .list("Tag")
        .into_iter()
        .filter_map(|t| Some((t.get("Key")?.to_owned(), t.get("Value").map(str::to_owned))))
        .collect();
    for id in ids(ctx)? {
        let kind = kind_of(&id)?;
        let mut resource = ctx.find(kind, &id)?;
        let mut set = resource["tagSet"].as_array().cloned().unwrap_or_default();
        // With no tags named, all go; with a value, only a tag with it.
        set.retain(|tag| {
            !asked.is_empty()
                && !asked.iter().any(|(key, value)| {
                    tag["key"] == key.as_str()
                        && value.as_ref().is_none_or(|v| tag["value"] == v.as_str())
                })
        });
        resource["tagSet"] = json!(set);
        ctx.put(&id, &resource)?;
    }
    Ok(done())
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    let filters = ctx.fields.filters();
    let resources = records::every_kind(ctx.store, &ctx.region).map_err(Fault::internal)?;
    let mut tags = Vec::new();
    for (kind, resource) in resources {
        let Some(kind) = KINDS.iter().find(|k| k.name == kind) else {
            continue;
        };
        for tag in resource["tagSet"].as_array().cloned().unwrap_or_default() {
            tags.push(json!({
                "resourceId": resource[kind.id_field],
                "resourceType": kind.name,
                "key": tag["key"],
                "value": tag["value"],
            }));
        }
    }
    let matching: Vec<Value> = tags
        .into_iter()
        .filter(|t| filters::matches(t, &filters, &[]))
        .collect();
    let (page, next) = page(ctx, matching)?;
    Ok(json!({ "tagSet": page, "nextToken": next }))
}
