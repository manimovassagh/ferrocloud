//! Tags on instances, snapshots and groups, by their ARNs.

use super::records::{self, PARAMETER_GROUP, SUBNET_GROUP};
use super::{Ctx, instances, invalid, snapshots, xml};
use crate::protocol::Fault;

/// The ARN named, once it's known to name something there.
fn resource(ctx: &Ctx) -> Result<String, Fault> {
    let arn = ctx.params.required("ResourceName")?;
    let parts: Vec<&str> = arn.splitn(7, ':').collect();
    if parts.len() != 7 || parts[0] != "arn" || parts[2] != "rds" {
        return Err(invalid(format!("Invalid resource name: {arn}")));
    }
    let name = parts[6];
    let known = match parts[5] {
        "db" => instances::found(ctx, name).map(|db| db.resource == arn)?,
        "snapshot" => snapshots::found(ctx, name).map(|s| s.resource == arn)?,
        "subgrp" => records::group(ctx.store, SUBNET_GROUP, name)
            .map_err(Fault::internal)?
            .ok_or_else(|| {
                Fault::new(
                    404,
                    "DBSubnetGroupNotFoundFault",
                    format!("DBSubnetGroup {name} not found."),
                )
            })
            .map(|g| g["arn"] == arn)?,
        "pg" => records::group(ctx.store, PARAMETER_GROUP, name)
            .map_err(Fault::internal)?
            .ok_or_else(|| {
                Fault::new(
                    404,
                    "DBParameterGroupNotFound",
                    format!("DBParameterGroup not found: {name}"),
                )
            })
            .map(|g| g["arn"] == arn)?,
        _ => false,
    };
    if !known {
        return Err(invalid(format!("Invalid resource name: {arn}")));
    }
    Ok(arn.to_owned())
}

pub fn add(ctx: &Ctx) -> Result<(), Fault> {
    let arn = resource(ctx)?;
    records::add_tags(ctx.store, &arn, &ctx.params.named_tags("Tags", "Tag"))
        .map_err(Fault::internal)
}

pub fn remove(ctx: &Ctx) -> Result<(), Fault> {
    let arn = resource(ctx)?;
    records::remove_tags(ctx.store, &arn, &ctx.params.values("TagKeys")).map_err(Fault::internal)
}

pub fn list(ctx: &Ctx) -> Result<String, Fault> {
    let arn = resource(ctx)?;
    Ok(xml::tag_list(
        &records::tags(ctx.store, &arn).map_err(Fault::internal)?,
    ))
}
