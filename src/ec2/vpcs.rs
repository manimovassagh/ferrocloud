//! VPCs: making, describing and deleting them, their DNS attributes, and
//! the DHCP options and network ACLs they come with.

use serde_json::{Value, json};

use super::cidr::Cidr;
use super::{
    Ctx, DHCP_OPTIONS, INTERNET_GATEWAY, NETWORK_ACL, ROUTE_TABLE, SECURITY_GROUP, SUBNET, VPC,
    defaults, describe as describe_kind, done, in_use, invalid, records,
};
use crate::ACCOUNT;
use crate::protocol::Fault;

/// The attributes `DescribeVpcAttribute` reads, and what they start as.
const ATTRIBUTES: &[&str] = &[
    "enableDnsSupport",
    "enableDnsHostnames",
    "enableNetworkAddressUsageMetrics",
];

/// Keeps a new VPC, and nothing else.
pub fn make(
    ctx: &Ctx,
    cidr: Cidr,
    is_default: bool,
    tags: Value,
    tenancy: &str,
    dhcp_options: &str,
) -> Result<Value, Fault> {
    let id = records::new_id("vpc");
    let vpc = json!({
        "cidrBlock": cidr.to_string(),
        "dhcpOptionsId": dhcp_options,
        "state": "available",
        "vpcId": id,
        "ownerId": ACCOUNT,
        "instanceTenancy": tenancy,
        "cidrBlockAssociationSet": [{
            "associationId": records::new_id("vpc-cidr-assoc"),
            "cidrBlock": cidr.to_string(),
            "cidrBlockState": {"state": "associated"},
        }],
        "ipv6CidrBlockAssociationSet": [],
        "isDefault": is_default,
        "tagSet": tags,
        "_attributes": {
            "enableDnsSupport": true,
            // A default VPC gives instances DNS names; others don't, at first.
            "enableDnsHostnames": is_default,
            "enableNetworkAddressUsageMetrics": false,
        },
    });
    ctx.add(&VPC, &id, &vpc)?;
    Ok(vpc)
}

/// A VPC's default network ACL: everything in and out allowed.
pub fn make_default_acl(ctx: &Ctx, vpc_id: &str) -> Result<(), Fault> {
    let id = records::new_id("acl");
    let entry = |egress: bool, number: u32, action: &str| {
        json!({"ruleNumber": number, "protocol": "-1", "ruleAction": action,
               "egress": egress, "cidrBlock": "0.0.0.0/0"})
    };
    ctx.add(
        &NETWORK_ACL,
        &id,
        &json!({
            "networkAclId": id,
            "vpcId": vpc_id,
            "default": true,
            "entrySet": [
                entry(true, 100, "allow"), entry(true, 32767, "deny"),
                entry(false, 100, "allow"), entry(false, 32767, "deny"),
            ],
            "associationSet": [],
            "tagSet": [],
            "ownerId": ACCOUNT,
        }),
    )
}

/// Puts a new subnet under its VPC's default network ACL.
pub fn associate_acl(ctx: &Ctx, vpc_id: &str, subnet_id: &str) -> Result<(), Fault> {
    let Some(mut acl) = ctx
        .all(&NETWORK_ACL)?
        .into_iter()
        .find(|acl| acl["vpcId"] == vpc_id && acl["default"] == true)
    else {
        return Ok(());
    };
    let acl_id = acl["networkAclId"].as_str().unwrap_or_default().to_owned();
    if let Some(list) = acl["associationSet"].as_array_mut() {
        list.push(json!({
            "networkAclAssociationId": records::new_id("aclassoc"),
            "networkAclId": acl_id,
            "subnetId": subnet_id,
        }));
    }
    ctx.put(&acl_id, &acl)
}

/// Takes a deleted subnet off every network ACL.
pub fn dissociate_acl(ctx: &Ctx, subnet_id: &str) -> Result<(), Fault> {
    for mut acl in ctx.all(&NETWORK_ACL)? {
        let Some(list) = acl["associationSet"].as_array_mut() else {
            continue;
        };
        let before = list.len();
        list.retain(|a| a["subnetId"] != subnet_id);
        if list.len() != before {
            let id = acl["networkAclId"].as_str().unwrap_or_default().to_owned();
            ctx.put(&id, &acl)?;
        }
    }
    Ok(())
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let text = ctx.fields.required("CidrBlock")?;
    let cidr = Cidr::parse(text)
        .filter(|c| (16..=28).contains(&c.prefix))
        .ok_or_else(|| {
            Fault::bad_request("InvalidVpc.Range", format!("The CIDR '{text}' is invalid."))
        })?;
    let tenancy = ctx.fields.get("InstanceTenancy").unwrap_or("default");
    if !matches!(tenancy, "default" | "dedicated" | "host") {
        return Err(invalid(format!(
            "Value ({tenancy}) for parameter instanceTenancy is invalid"
        )));
    }
    let vpc = defaults::make_vpc(ctx, cidr, false, ctx.new_tags(&VPC), tenancy)?;
    Ok(json!({ "vpc": vpc }))
}

pub fn create_default(ctx: &Ctx) -> Result<Value, Fault> {
    if let Some(id) = defaults::default_vpc_id(ctx)? {
        return Err(Fault::bad_request(
            "DefaultVpcAlreadyExists",
            format!("A Default VPC already exists for this account in this region: {id}"),
        ));
    }
    Ok(json!({ "vpc": defaults::make_default_vpc(ctx)? }))
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(
        ctx,
        &VPC,
        "VpcId",
        &[("cidr", "cidrBlock"), ("is-default", "isDefault")],
        |vpc| vpc,
    )
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("VpcId")?;
    ctx.find(&VPC, id)?;
    let blocked = |what: &str| {
        in_use(format!(
            "The vpc '{id}' has dependencies and cannot be deleted. ({what})"
        ))
    };
    let of_vpc = |r: &Value| r["vpcId"] == id;
    if ctx.all(&SUBNET)?.iter().any(of_vpc) {
        return Err(blocked("subnets"));
    }
    if ctx
        .all(&INTERNET_GATEWAY)?
        .iter()
        .any(|g| super::gateways::attached_to(g) == Some(id))
    {
        return Err(blocked("an internet gateway"));
    }
    let groups = ctx.all(&SECURITY_GROUP)?;
    if groups
        .iter()
        .any(|g| of_vpc(g) && g["groupName"] != "default")
    {
        return Err(blocked("security groups"));
    }
    let tables = ctx.all(&ROUTE_TABLE)?;
    if tables
        .iter()
        .any(|t| of_vpc(t) && !super::route_tables::is_main(t))
    {
        return Err(blocked("route tables"));
    }
    // What it came with goes with it.
    for group in groups.iter().filter(|g| of_vpc(g)) {
        ctx.remove(group["groupId"].as_str().unwrap_or_default())?;
    }
    for table in tables.iter().filter(|t| of_vpc(t)) {
        ctx.remove(table["routeTableId"].as_str().unwrap_or_default())?;
    }
    for acl in ctx.all(&NETWORK_ACL)?.iter().filter(|a| of_vpc(a)) {
        ctx.remove(acl["networkAclId"].as_str().unwrap_or_default())?;
    }
    ctx.remove(id)?;
    Ok(done())
}

pub fn describe_attribute(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("VpcId")?;
    let attribute = ctx.fields.required("Attribute")?;
    let vpc = ctx.find(&VPC, id)?;
    if !ATTRIBUTES.contains(&attribute) {
        return Err(invalid(format!(
            "Value ({attribute}) for parameter attribute is invalid. Unknown attribute."
        )));
    }
    let value = vpc["_attributes"][attribute].as_bool().unwrap_or(false);
    Ok(json!({ "vpcId": id, attribute: {"value": value} }))
}

pub fn modify_attribute(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("VpcId")?;
    let mut vpc = ctx.find(&VPC, id)?;
    let mut changed = false;
    for attribute in ATTRIBUTES {
        // `EnableDnsSupport.Value`.
        let mut name = attribute.to_string();
        name[..1].make_ascii_uppercase();
        if let Some(value) = ctx.fields.flag(&format!("{name}.Value")) {
            vpc["_attributes"][*attribute] = json!(value);
            changed = true;
        }
    }
    if !changed {
        return Err(Fault::bad_request(
            "MissingParameter",
            "The request must contain one attribute to modify",
        ));
    }
    if vpc["_attributes"]["enableDnsHostnames"] == true
        && vpc["_attributes"]["enableDnsSupport"] == false
    {
        return Err(invalid(
            "enableDnsHostnames can't be true while enableDnsSupport is false",
        ));
    }
    ctx.put(id, &vpc)?;
    Ok(done())
}

pub fn describe_dhcp_options(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(
        ctx,
        &DHCP_OPTIONS,
        "DhcpOptionsId",
        &[
            ("key", "dhcpConfiguration.key"),
            ("value", "dhcpConfiguration.value.value"),
        ],
        |options| options,
    )
}

pub fn describe_network_acls(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(ctx, &NETWORK_ACL, "NetworkAclId", &[], |acl| acl)
}
