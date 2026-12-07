//! Subnet groups and parameter groups: kept and given back, with no
//! effect on the servers (there's no network to place them in, and their
//! settings are the image's own).

use serde_json::{Value, json};

use super::records::{self, PARAMETER_GROUP, SUBNET_GROUP};
use super::{Ctx, checks, invalid};
use crate::databases::{Kind, records as core};
use crate::protocol::Fault;
use crate::query::element;

fn subnet_not_found(name: &str) -> Fault {
    Fault::new(
        404,
        "DBSubnetGroupNotFoundFault",
        format!("DBSubnetGroup {name} not found."),
    )
}

fn parameters_not_found(name: &str) -> Fault {
    Fault::new(
        404,
        "DBParameterGroupNotFound",
        format!("DBParameterGroup not found: {name}"),
    )
}

/// Whether an instance uses the group, by its key in an instance's details.
fn in_use(ctx: &Ctx, key: &str, name: &str) -> Result<bool, Fault> {
    Ok(core::databases(ctx.store)
        .map_err(|e| Fault::internal(format!("{e:?}")))?
        .iter()
        .any(|db| db.details[key] == name))
}

fn subnet_group_xml(group: &Value) -> String {
    let subnets: String = group["subnets"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, subnet)| {
            let zone = format!(
                "{}{}",
                group["region"].as_str().unwrap_or("us-east-1"),
                ["a", "b", "c"][i % 3]
            );
            format!(
                "<Subnet>{}<SubnetAvailabilityZone>{}</SubnetAvailabilityZone>{}</Subnet>",
                element("SubnetIdentifier", subnet.as_str().unwrap_or_default()),
                element("Name", &zone),
                element("SubnetStatus", "Active")
            )
        })
        .collect();
    format!(
        "<DBSubnetGroup>{}{}{}{}<Subnets>{subnets}</Subnets>{}<SupportedNetworkTypes><member>IPV4</member></SupportedNetworkTypes></DBSubnetGroup>",
        element(
            "DBSubnetGroupName",
            group["name"].as_str().unwrap_or_default()
        ),
        element(
            "DBSubnetGroupDescription",
            group["description"].as_str().unwrap_or_default()
        ),
        element("VpcId", group["vpc"].as_str().unwrap_or_default()),
        element("SubnetGroupStatus", "Complete"),
        element(
            "DBSubnetGroupArn",
            group["arn"].as_str().unwrap_or_default()
        ),
    )
}

pub fn create_subnet_group(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let name = p.required("DBSubnetGroupName")?.to_ascii_lowercase();
    if name == "default" {
        return Err(invalid("The DB subnet group name default is reserved."));
    }
    let description = p.required("DBSubnetGroupDescription")?;
    let subnets = p.named_values("SubnetIds", "SubnetIdentifier");
    if subnets.is_empty() {
        return Err(invalid("SubnetIds is required"));
    }
    let group = json!({
        "name": name,
        "description": description,
        "subnets": subnets,
        // Made up, the same for the same name: no VPCs are kept yet.
        "vpc": format!("vpc-{}", &crate::md5::md5_hex(name.as_bytes())[..17]),
        "region": ctx.region,
        "arn": ctx.arn("subgrp", &name),
    });
    if !records::add_group(ctx.store, SUBNET_GROUP, &name, &group).map_err(Fault::internal)? {
        return Err(Fault::bad_request(
            "DBSubnetGroupAlreadyExists",
            format!("The DB subnet group '{name}' already exists."),
        ));
    }
    records::add_tags(
        ctx.store,
        group["arn"].as_str().unwrap_or_default(),
        &p.named_tags("Tags", "Tag"),
    )
    .map_err(Fault::internal)?;
    Ok(subnet_group_xml(&group))
}

pub fn describe_subnet_groups(ctx: &Ctx) -> Result<String, Fault> {
    let groups = match ctx
        .params
        .get("DBSubnetGroupName")
        .filter(|n| !n.is_empty())
    {
        Some(name) => {
            let name = name.to_ascii_lowercase();
            vec![
                records::group(ctx.store, SUBNET_GROUP, &name)
                    .map_err(Fault::internal)?
                    .ok_or_else(|| subnet_not_found(&name))?,
            ]
        }
        None => records::groups(ctx.store, SUBNET_GROUP).map_err(Fault::internal)?,
    };
    let items: String = groups.iter().map(subnet_group_xml).collect();
    Ok(format!("<DBSubnetGroups>{items}</DBSubnetGroups>"))
}

pub fn modify_subnet_group(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let name = p.required("DBSubnetGroupName")?.to_ascii_lowercase();
    let mut group = records::group(ctx.store, SUBNET_GROUP, &name)
        .map_err(Fault::internal)?
        .ok_or_else(|| subnet_not_found(&name))?;
    if let Some(description) = p.get("DBSubnetGroupDescription") {
        group["description"] = json!(description);
    }
    let subnets = p.named_values("SubnetIds", "SubnetIdentifier");
    if !subnets.is_empty() {
        group["subnets"] = json!(subnets);
    }
    records::put_group(ctx.store, SUBNET_GROUP, &name, &group).map_err(Fault::internal)?;
    Ok(subnet_group_xml(&group))
}

pub fn delete_subnet_group(ctx: &Ctx) -> Result<(), Fault> {
    let name = ctx
        .params
        .required("DBSubnetGroupName")?
        .to_ascii_lowercase();
    let group = records::group(ctx.store, SUBNET_GROUP, &name)
        .map_err(Fault::internal)?
        .ok_or_else(|| subnet_not_found(&name))?;
    if in_use(ctx, "subnet_group", &name)? {
        return Err(Fault::bad_request(
            "InvalidDBSubnetGroupStateFault",
            format!(
                "Cannot delete the subnet group '{name}' because at least one database instance: is still using it."
            ),
        ));
    }
    records::remove_group(ctx.store, SUBNET_GROUP, &name).map_err(Fault::internal)?;
    records::forget(ctx.store, group["arn"].as_str().unwrap_or_default()).map_err(Fault::internal)
}

/// The families there are: `postgres17`, `mysql8.4`, `mariadb11.4`…
fn families() -> Vec<String> {
    Kind::ALL
        .into_iter()
        .flat_map(|kind| {
            kind.releases()
                .iter()
                .map(move |r| format!("{}{}", kind.name(), r.major))
        })
        .collect()
}

/// A default group, there for each family without being made.
fn default_group(ctx: &Ctx, name: &str) -> Option<Value> {
    let family = name.strip_prefix("default.")?;
    families().iter().any(|f| f == family).then(|| {
        json!({
            "name": name,
            "family": family,
            "description": format!("Default parameter group for {family}"),
            "arn": ctx.arn("pg", name),
            "parameters": {},
        })
    })
}

fn parameter_group(ctx: &Ctx, name: &str) -> Result<Value, Fault> {
    let name = name.to_ascii_lowercase();
    if let Some(group) = default_group(ctx, &name) {
        return Ok(group);
    }
    records::group(ctx.store, PARAMETER_GROUP, &name)
        .map_err(Fault::internal)?
        .ok_or_else(|| parameters_not_found(&name))
}

fn parameter_group_xml(group: &Value) -> String {
    format!(
        "<DBParameterGroup>{}{}{}{}</DBParameterGroup>",
        element(
            "DBParameterGroupName",
            group["name"].as_str().unwrap_or_default()
        ),
        element(
            "DBParameterGroupFamily",
            group["family"].as_str().unwrap_or_default()
        ),
        element(
            "Description",
            group["description"].as_str().unwrap_or_default()
        ),
        element(
            "DBParameterGroupArn",
            group["arn"].as_str().unwrap_or_default()
        ),
    )
}

pub fn create_parameter_group(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let name = checks::identifier("DBParameterGroupName", p.required("DBParameterGroupName")?)?;
    let family = p.required("DBParameterGroupFamily")?;
    if !families().iter().any(|f| f == family) {
        return Err(invalid(format!(
            "DBParameterGroupFamily {family} is not a valid family. ferrocloud has {}.",
            families().join(", ")
        )));
    }
    let group = json!({
        "name": name,
        "family": family,
        "description": p.required("Description")?,
        "arn": ctx.arn("pg", &name),
        "parameters": {},
    });
    if !records::add_group(ctx.store, PARAMETER_GROUP, &name, &group).map_err(Fault::internal)? {
        return Err(Fault::bad_request(
            "DBParameterGroupAlreadyExists",
            format!("Parameter group {name} already exists"),
        ));
    }
    records::add_tags(
        ctx.store,
        group["arn"].as_str().unwrap_or_default(),
        &p.named_tags("Tags", "Tag"),
    )
    .map_err(Fault::internal)?;
    Ok(parameter_group_xml(&group))
}

pub fn describe_parameter_groups(ctx: &Ctx) -> Result<String, Fault> {
    let groups = match ctx
        .params
        .get("DBParameterGroupName")
        .filter(|n| !n.is_empty())
    {
        Some(name) => vec![parameter_group(ctx, name)?],
        None => {
            // The defaults the instances use, and those made.
            let mut groups: Vec<Value> = Vec::new();
            for db in core::databases(ctx.store).map_err(|e| Fault::internal(format!("{e:?}")))? {
                let name = db.details["parameter_group"].as_str().unwrap_or_default();
                if let Some(group) = default_group(ctx, name)
                    && !groups.contains(&group)
                {
                    groups.push(group);
                }
            }
            groups.extend(records::groups(ctx.store, PARAMETER_GROUP).map_err(Fault::internal)?);
            groups
        }
    };
    let items: String = groups.iter().map(parameter_group_xml).collect();
    Ok(format!("<DBParameterGroups>{items}</DBParameterGroups>"))
}

pub fn modify_parameter_group(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let name = p.required("DBParameterGroupName")?.to_ascii_lowercase();
    if name.starts_with("default.") {
        return Err(invalid("Default parameter groups cannot be modified."));
    }
    let mut group = parameter_group(ctx, &name)?;
    for fields in p.items("Parameters", "Parameter") {
        let field = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        let Some(parameter) = field("ParameterName") else {
            continue;
        };
        group["parameters"][parameter] = json!({
            "value": field("ParameterValue").unwrap_or_default(),
            "apply_method": field("ApplyMethod").unwrap_or("immediate"),
        });
    }
    records::put_group(ctx.store, PARAMETER_GROUP, &name, &group).map_err(Fault::internal)?;
    Ok(element("DBParameterGroupName", &name))
}

pub fn describe_parameters(ctx: &Ctx) -> Result<String, Fault> {
    let group = parameter_group(ctx, ctx.params.required("DBParameterGroupName")?)?;
    // Only the ones set are known: the engine's own defaults aren't kept.
    if ctx.params.get("Source").is_some_and(|s| s != "user") {
        return Ok("<Parameters/>".to_owned());
    }
    let items: String = group["parameters"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, set)| {
            format!(
                "<Parameter>{}{}{}{}{}{}{}</Parameter>",
                element("ParameterName", name),
                element("ParameterValue", set["value"].as_str().unwrap_or_default()),
                element(
                    "ApplyMethod",
                    set["apply_method"].as_str().unwrap_or("immediate")
                ),
                element("Source", "user"),
                element("IsModifiable", "true"),
                element("ApplyType", "dynamic"),
                element("DataType", "string"),
            )
        })
        .collect();
    Ok(format!("<Parameters>{items}</Parameters>"))
}

pub fn delete_parameter_group(ctx: &Ctx) -> Result<(), Fault> {
    let name = ctx
        .params
        .required("DBParameterGroupName")?
        .to_ascii_lowercase();
    if name.starts_with("default.") {
        return Err(Fault::bad_request(
            "InvalidDBParameterGroupState",
            "Default DBParameterGroup cannot be deleted",
        ));
    }
    let group = parameter_group(ctx, &name)?;
    if in_use(ctx, "parameter_group", &name)? {
        return Err(Fault::bad_request(
            "InvalidDBParameterGroupState",
            format!(
                "One or more database instances are still members of this parameter group {name}, so the group cannot be deleted"
            ),
        ));
    }
    records::remove_group(ctx.store, PARAMETER_GROUP, &name).map_err(Fault::internal)?;
    records::forget(ctx.store, group["arn"].as_str().unwrap_or_default()).map_err(Fault::internal)
}
