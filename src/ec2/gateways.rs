//! Internet gateways: made on their own, then attached to one VPC.

use serde_json::{Value, json};

use super::{Ctx, INTERNET_GATEWAY, VPC, describe as describe_kind, done, in_use, records};
use crate::ACCOUNT;
use crate::protocol::Fault;

pub fn make(ctx: &Ctx, tags: Value) -> Result<Value, Fault> {
    let id = records::new_id("igw");
    let gateway = json!({
        "attachmentSet": [],
        "internetGatewayId": id,
        "ownerId": ACCOUNT,
        "tagSet": tags,
    });
    ctx.add(&INTERNET_GATEWAY, &id, &gateway)?;
    Ok(gateway)
}

/// The VPC a gateway is attached to.
pub fn attached_to(gateway: &Value) -> Option<&str> {
    gateway["attachmentSet"].as_array()?.first()?["vpcId"].as_str()
}

pub fn attach_to(ctx: &Ctx, id: &str, vpc_id: &str) -> Result<(), Fault> {
    let mut gateway = ctx.find(&INTERNET_GATEWAY, id)?;
    ctx.find(&VPC, vpc_id)?;
    if let Some(vpc) = attached_to(&gateway) {
        return Err(Fault::bad_request(
            "Resource.AlreadyAssociated",
            format!("resource {id} is already attached to network {vpc}"),
        ));
    }
    let taken = ctx
        .all(&INTERNET_GATEWAY)?
        .into_iter()
        .find(|g| attached_to(g) == Some(vpc_id));
    if let Some(other) = taken {
        return Err(Fault::bad_request(
            "Resource.AlreadyAssociated",
            format!(
                "Network {vpc_id} already has an internet gateway attached ({})",
                other["internetGatewayId"].as_str().unwrap_or_default()
            ),
        ));
    }
    gateway["attachmentSet"] = json!([{"vpcId": vpc_id, "state": "available"}]);
    ctx.put(id, &gateway)
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let gateway = make(ctx, ctx.new_tags(&INTERNET_GATEWAY))?;
    Ok(json!({ "internetGateway": gateway }))
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(ctx, &INTERNET_GATEWAY, "InternetGatewayId", &[], |g| g)
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("InternetGatewayId")?;
    let gateway = ctx.find(&INTERNET_GATEWAY, id)?;
    if attached_to(&gateway).is_some() {
        return Err(in_use(format!(
            "The internetGateway '{id}' has dependencies and cannot be deleted."
        )));
    }
    ctx.remove(id)?;
    Ok(done())
}

pub fn attach(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("InternetGatewayId")?;
    let vpc_id = ctx.fields.required("VpcId")?;
    attach_to(ctx, id, vpc_id)?;
    Ok(done())
}

pub fn detach(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("InternetGatewayId")?;
    let vpc_id = ctx.fields.required("VpcId")?;
    let mut gateway = ctx.find(&INTERNET_GATEWAY, id)?;
    ctx.find(&VPC, vpc_id)?;
    if attached_to(&gateway) != Some(vpc_id) {
        return Err(Fault::bad_request(
            "Gateway.NotAttached",
            format!("resource {id} is not attached to network {vpc_id}"),
        ));
    }
    gateway["attachmentSet"] = json!([]);
    ctx.put(id, &gateway)?;
    Ok(done())
}
