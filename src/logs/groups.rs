//! Log groups: making, describing and deleting them, how long they keep
//! lines, their keys and tags.

use serde_json::{Map, Value, json};

use super::{Ctx, fault, group_name, invalid, name_of, not_found, tag_object};
use crate::journal::records::{self, Group};
use crate::json_input::Input;
use crate::protocol::Fault;

pub fn create(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = input.required("logGroupName", "InvalidParameterException")?;
    let class = input.text("logGroupClass").unwrap_or("STANDARD");
    if !["STANDARD", "INFREQUENT_ACCESS", "DELIVERY"].contains(&class) {
        return Err(invalid(format!("logGroupClass {class} isn't one AWS has")));
    }
    records::create_group(
        ctx.db,
        &ctx.region,
        name,
        ctx.now,
        class,
        input.text("kmsKeyId"),
        &tag_object(input, "tags"),
    )
    .map_err(fault)?;
    Ok(json!({}))
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    records::delete_group(ctx.db, &ctx.region, &group_name(input)?).map_err(fault)?;
    Ok(json!({}))
}

/// That the group a request names is there.
pub fn exists(ctx: &Ctx, input: &Input) -> Result<Group, Fault> {
    records::group(ctx.db, &ctx.region, &group_name(input)?).map_err(fault)
}

fn described(ctx: &Ctx, group: &Group) -> Value {
    let arn = ctx.group_arn(&group.name);
    let mut out = json!({
        "logGroupName": group.name,
        "creationTime": group.created,
        "metricFilterCount": group.filters,
        "arn": format!("{arn}:*"),
        "logGroupArn": arn,
        "storedBytes": group.bytes,
        "logGroupClass": group.class,
        "dataProtectionStatus": "DISABLED",
    });
    if let Some(days) = group.retention {
        out["retentionInDays"] = json!(days);
    }
    if let Some(kms) = &group.kms {
        out["kmsKeyId"] = json!(kms);
    }
    out
}

pub fn describe(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let prefix = input.text("logGroupNamePrefix").unwrap_or_default();
    let pattern = input.text("logGroupNamePattern");
    if !prefix.is_empty() && pattern.is_some() {
        return Err(invalid(
            "logGroupNamePrefix and logGroupNamePattern can't be used together",
        ));
    }
    let wanted: Vec<String> = input
        .texts("logGroupIdentifiers")
        .iter()
        .map(|id| name_of(id))
        .collect();
    let mut all = records::groups(ctx.db, &ctx.region, prefix, pattern).map_err(fault)?;
    if !wanted.is_empty() {
        all.retain(|g| wanted.contains(&g.name));
    }
    let limit = input.number("limit").unwrap_or(50).clamp(1, 50) as usize;
    let after = input.text("nextToken").unwrap_or_default();
    let page: Vec<&Group> = all
        .iter()
        .filter(|g| after.is_empty() || g.name.as_str() > after)
        .take(limit + 1)
        .collect();
    let more = page.len() > limit;
    let page = &page[..page.len().min(limit)];
    let mut out = json!({
        "logGroups": page.iter().map(|g| described(ctx, g)).collect::<Vec<_>>(),
    });
    if more && let Some(last) = page.last() {
        out["nextToken"] = json!(last.name);
    }
    Ok(out)
}

pub fn put_retention(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let days = input
        .number("retentionInDays")
        .ok_or_else(|| invalid("retentionInDays is required"))?;
    let days = u32::try_from(days).map_err(|_| invalid("retentionInDays is out of range"))?;
    records::set_retention(ctx.db, &ctx.region, &group_name(input)?, Some(days)).map_err(fault)?;
    Ok(json!({}))
}

pub fn delete_retention(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    records::set_retention(ctx.db, &ctx.region, &group_name(input)?, None).map_err(fault)?;
    Ok(json!({}))
}

pub fn associate_key(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let key = input.required("kmsKeyId", "InvalidParameterException")?;
    records::set_kms(ctx.db, &ctx.region, &group_name(input)?, Some(key)).map_err(fault)?;
    Ok(json!({}))
}

pub fn disassociate_key(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    records::set_kms(ctx.db, &ctx.region, &group_name(input)?, None).map_err(fault)?;
    Ok(json!({}))
}

/// Changes a group's tags.
fn retag(ctx: &Ctx, name: &str, change: impl FnOnce(&mut Map<String, Value>)) -> Result<(), Fault> {
    let group = records::group(ctx.db, &ctx.region, name).map_err(fault)?;
    let mut tags = group.tags;
    change(&mut tags);
    if tags.len() > 50 {
        return Err(invalid("a log group takes at most 50 tags"));
    }
    records::set_tags(ctx.db, &ctx.region, name, &tags).map_err(fault)
}

/// The group a tag operation's ARN names.
fn group_of_arn(ctx: &Ctx, input: &Input) -> Result<String, Fault> {
    let arn = input.required("resourceArn", "InvalidParameterException")?;
    if !arn.contains(":log-group:") {
        return Err(not_found(format!(
            "ferrocloud keeps tags on log groups only, not {arn}"
        )));
    }
    let name = name_of(arn);
    records::group(ctx.db, &ctx.region, &name).map_err(fault)?;
    Ok(name)
}

pub fn tag_group(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let new = tag_object(input, "tags");
    retag(ctx, &group_name(input)?, |tags| tags.extend(new))?;
    Ok(json!({}))
}

pub fn untag_group(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let keys = input.texts("tags");
    retag(ctx, &group_name(input)?, |tags| {
        keys.iter().for_each(|k| {
            tags.remove(k);
        });
    })?;
    Ok(json!({}))
}

pub fn list_group_tags(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = exists(ctx, input)?;
    Ok(json!({ "tags": group.tags }))
}

pub fn tag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = group_of_arn(ctx, input)?;
    let new = tag_object(input, "tags");
    retag(ctx, &name, |tags| tags.extend(new))?;
    Ok(json!({}))
}

pub fn untag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = group_of_arn(ctx, input)?;
    let keys = input.texts("tagKeys");
    retag(ctx, &name, |tags| {
        keys.iter().for_each(|k| {
            tags.remove(k);
        });
    })?;
    Ok(json!({}))
}

pub fn list_tags(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = group_of_arn(ctx, input)?;
    let group = records::group(ctx.db, &ctx.region, &name).map_err(fault)?;
    Ok(json!({ "tags": group.tags }))
}
