//! A parameter's versions, oldest first, and labels on them. A label is
//! on one version at a time: putting it on another moves it.

use serde_json::{Value, json};

use super::{Ctx, SPACE, fault, invalid, name_in, not_found, shown};
use crate::json_input::{Input, epoch};
use crate::protocol::Fault;
use crate::secrets::records::{self, Version};

pub fn history(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = name_in(input)?;
    let decrypt = input.flag("WithDecryption").unwrap_or(false);
    records::get(ctx.store, SPACE, name, ctx.now).map_err(fault)?;
    let mut versions = records::versions(ctx.store, SPACE, name).map_err(fault)?;
    versions.reverse();
    let all: Vec<Value> = versions
        .iter()
        .map(|v| {
            let mut item = json!({
                "Name": name,
                "Type": v.details["type"],
                "LastModifiedDate": epoch(v.created),
                "LastModifiedUser": v.details["user"],
                "Value": shown(v, decrypt),
                "Version": v.number,
                "Labels": v.labels,
                "Tier": v.details["tier"],
                "Policies": [],
                "DataType": v.details["data_type"],
            });
            for (field, key) in [
                ("KeyId", "key_id"),
                ("Description", "description"),
                ("AllowedPattern", "allowed_pattern"),
            ] {
                if let Some(text) = v.details[key].as_str() {
                    item[field] = json!(text);
                }
            }
            item
        })
        .collect();
    let size = input.number("MaxResults").unwrap_or(50).clamp(1, 50) as usize;
    let start: usize = input
        .text("NextToken")
        .map(|t| t.parse().unwrap_or(0))
        .unwrap_or(0);
    let mut reply = json!({
        "Parameters": all.iter().skip(start).take(size).collect::<Vec<_>>(),
    });
    if start + size < all.len() {
        reply["NextToken"] = json!((start + size).to_string());
    }
    Ok(reply)
}

/// A label SSM refuses: starting with `aws`, `ssm` or a digit, or with
/// characters other than letters, digits and `._-`.
fn bad_label(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    label.is_empty()
        || label.len() > 100
        || lower.starts_with("aws")
        || lower.starts_with("ssm")
        || label.starts_with(|c: char| c.is_ascii_digit())
        || !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The version `ParameterVersion` names, or the newest.
fn chosen(ctx: &Ctx, name: &str, input: &Input) -> Result<Version, Fault> {
    let versions = records::versions(ctx.store, SPACE, name).map_err(fault)?;
    match input.number("ParameterVersion") {
        Some(number) => versions
            .into_iter()
            .find(|v| v.number == number)
            .ok_or_else(|| {
                Fault::bad_request(
                    "ParameterVersionNotFound",
                    format!(
                        "Systems Manager could not find version {number} of {name}. Verify the version and try again."
                    ),
                )
            }),
        None => versions.into_iter().next().ok_or_else(|| not_found(name)),
    }
}

pub fn label(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = name_in(input)?;
    records::get(ctx.store, SPACE, name, ctx.now).map_err(fault)?;
    let labels = input.texts("Labels");
    if labels.is_empty() || labels.len() > 10 {
        return Err(invalid("Labels must have between 1 and 10 labels."));
    }
    let version = chosen(ctx, name, input)?;
    let (bad, good): (Vec<String>, Vec<String>) = labels.into_iter().partition(|l| bad_label(l));
    records::relabel(ctx.store, SPACE, name, &version.id, &good, &[]).map_err(fault)?;
    Ok(json!({ "InvalidLabels": bad, "ParameterVersion": version.number }))
}

pub fn unlabel(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = name_in(input)?;
    records::get(ctx.store, SPACE, name, ctx.now).map_err(fault)?;
    if input.number("ParameterVersion").is_none() {
        return Err(invalid("ParameterVersion is required."));
    }
    let version = chosen(ctx, name, input)?;
    let (removed, missing): (Vec<String>, Vec<String>) = input
        .texts("Labels")
        .into_iter()
        .partition(|l| version.labels.contains(l));
    records::relabel(ctx.store, SPACE, name, &version.id, &[], &removed).map_err(fault)?;
    Ok(json!({ "RemovedLabels": removed, "InvalidLabels": missing }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_labels_ssm_refuses() {
        assert!(!bad_label("prod"));
        assert!(!bad_label("release-1.2_x"));
        assert!(bad_label("1st"));
        assert!(bad_label("aws-thing"));
        assert!(bad_label("SSMx"));
        assert!(bad_label("has space"));
        assert!(bad_label(""));
    }
}
