//! What's there before anyone makes anything, as in a new AWS account:
//! each region's default VPC (`172.31.0.0/16`) with a subnet per zone, an
//! internet gateway and a route to it; and what every VPC comes with: its
//! main route table, default network ACL and default security group.

use serde_json::{Value, json};

use super::cidr::Cidr;
use super::{
    Ctx, DHCP_OPTIONS, VPC, gateways, records, route_tables, security_groups, subnets, vpcs, zones,
};
use crate::ACCOUNT;
use crate::protocol::Fault;

const DEFAULT_CIDR: &str = "172.31.0.0/16";

/// Makes the region's default VPC the first time the region is asked
/// about.
pub fn ensure(ctx: &Ctx) -> Result<(), Fault> {
    if records::has_any(ctx.store, &ctx.region).map_err(Fault::internal)? {
        return Ok(());
    }
    make_default_vpc(ctx).map(drop)
}

/// The default VPC's ID, if the region has one.
pub fn default_vpc_id(ctx: &Ctx) -> Result<Option<String>, Fault> {
    Ok(ctx
        .all(&VPC)?
        .into_iter()
        .find(|vpc| vpc["isDefault"] == true)
        .and_then(|vpc| vpc["vpcId"].as_str().map(str::to_owned)))
}

/// A default VPC with a subnet in each zone, an internet gateway and a
/// route to it.
pub fn make_default_vpc(ctx: &Ctx) -> Result<Value, Fault> {
    let cidr = Cidr::parse(DEFAULT_CIDR).expect("a valid range");
    let vpc = make_vpc(ctx, cidr, true, json!([]), "default")?;
    let vpc_id = vpc["vpcId"].as_str().unwrap_or_default().to_owned();
    for (i, (zone, _)) in zones::zones(&ctx.region).into_iter().enumerate() {
        let subnet = Cidr {
            base: cidr.base + (i as u32) * 4096,
            prefix: 20,
        };
        subnets::make(ctx, &vpc_id, subnet, &zone, true, json!([]))?;
    }
    let gateway = gateways::make(ctx, json!([]))?;
    let gateway_id = gateway["internetGatewayId"].as_str().unwrap_or_default();
    gateways::attach_to(ctx, gateway_id, &vpc_id)?;
    let main = route_tables::main_of(ctx, &vpc_id)?;
    route_tables::add_route(
        ctx,
        main["routeTableId"].as_str().unwrap_or_default(),
        json!({"destinationCidrBlock": "0.0.0.0/0", "gatewayId": gateway_id,
               "state": "active", "origin": "CreateRoute"}),
    )?;
    Ok(vpc)
}

/// A VPC with what it comes with: its main route table, default network
/// ACL and default security group.
pub fn make_vpc(
    ctx: &Ctx,
    cidr: Cidr,
    is_default: bool,
    tags: Value,
    tenancy: &str,
) -> Result<Value, Fault> {
    let vpc = vpcs::make(ctx, cidr, is_default, tags, tenancy, &dhcp_options(ctx)?)?;
    let vpc_id = vpc["vpcId"].as_str().unwrap_or_default().to_owned();
    route_tables::make(ctx, &vpc_id, true, json!([]))?;
    vpcs::make_default_acl(ctx, &vpc_id)?;
    security_groups::make_default(ctx, &vpc_id)?;
    Ok(vpc)
}

/// The region's DHCP options, which every VPC gets: AWS's own DNS.
fn dhcp_options(ctx: &Ctx) -> Result<String, Fault> {
    if let Some(found) = ctx.all(&DHCP_OPTIONS)?.into_iter().next() {
        return Ok(found["dhcpOptionsId"]
            .as_str()
            .unwrap_or_default()
            .to_owned());
    }
    let id = records::new_id("dopt");
    let domain = if ctx.region == "us-east-1" {
        "ec2.internal".to_owned()
    } else {
        format!("{}.compute.internal", ctx.region)
    };
    ctx.add(
        &DHCP_OPTIONS,
        &id,
        &json!({
            "dhcpOptionsId": id,
            "dhcpConfigurationSet": [
                {"key": "domain-name", "valueSet": [{"value": domain}]},
                {"key": "domain-name-servers", "valueSet": [{"value": "AmazonProvidedDNS"}]},
            ],
            "ownerId": ACCOUNT,
            "tagSet": [],
        }),
    )?;
    Ok(id)
}
