//! Subnets: ranges of a VPC's addresses in one availability zone.

use serde_json::{Value, json};

use super::cidr::Cidr;
use super::{
    Ctx, NETWORK_INTERFACE, SUBNET, VPC, describe as describe_kind, done, invalid, records,
    route_tables, vpcs, zones,
};
use crate::ACCOUNT;
use crate::protocol::Fault;

/// Keeps a new subnet, under its VPC's default network ACL.
pub fn make(
    ctx: &Ctx,
    vpc_id: &str,
    cidr: Cidr,
    zone: &str,
    default_for_az: bool,
    tags: Value,
) -> Result<Value, Fault> {
    let id = records::new_id("subnet");
    let subnet = json!({
        "subnetId": id,
        "subnetArn": ctx.arn("subnet", &id),
        "state": "available",
        "vpcId": vpc_id,
        "cidrBlock": cidr.to_string(),
        "ipv6CidrBlockAssociationSet": [],
        // AWS keeps five of each subnet's addresses for itself.
        "availableIpAddressCount": cidr.size().saturating_sub(5),
        "availabilityZone": zone,
        "availabilityZoneId": zones::zone_id(&ctx.region, zone),
        "defaultForAz": default_for_az,
        "mapPublicIpOnLaunch": default_for_az,
        "mapCustomerOwnedIpOnLaunch": false,
        "assignIpv6AddressOnCreation": false,
        "enableDns64": false,
        "ipv6Native": false,
        "privateDnsNameOptionsOnLaunch": {
            "hostnameType": "ip-name",
            "enableResourceNameDnsARecord": false,
            "enableResourceNameDnsAAAARecord": false,
        },
        "ownerId": ACCOUNT,
        "tagSet": tags,
    });
    ctx.add(&SUBNET, &id, &subnet)?;
    vpcs::associate_acl(ctx, vpc_id, &id)?;
    Ok(subnet)
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let vpc_id = ctx.fields.required("VpcId")?;
    let vpc = ctx.find(&VPC, vpc_id)?;
    let text = ctx.fields.required("CidrBlock")?;
    let range = || {
        Fault::bad_request(
            "InvalidSubnet.Range",
            format!("The CIDR '{text}' is invalid."),
        )
    };
    let cidr = Cidr::parse(text)
        .filter(|c| (16..=28).contains(&c.prefix))
        .ok_or_else(range)?;
    let vpc_cidr = vpc["cidrBlock"].as_str().and_then(Cidr::parse);
    if !vpc_cidr.is_some_and(|v| v.contains(cidr)) {
        return Err(range());
    }
    let taken = ctx.all(&SUBNET)?.into_iter().any(|s| {
        s["vpcId"] == vpc_id
            && s["cidrBlock"]
                .as_str()
                .and_then(Cidr::parse)
                .is_some_and(|other| other.overlaps(cidr))
    });
    if taken {
        return Err(Fault::bad_request(
            "InvalidSubnet.Conflict",
            format!("The CIDR '{text}' conflicts with another subnet"),
        ));
    }
    let zone = match (
        ctx.fields.get("AvailabilityZone"),
        ctx.fields.get("AvailabilityZoneId"),
    ) {
        (Some(zone), _) => zone.to_owned(),
        (None, Some(id)) => zones::zone_name(&ctx.region, id).ok_or_else(|| {
            invalid(format!(
                "Value ({id}) for parameter availabilityZoneId is invalid"
            ))
        })?,
        (None, None) => zones::zones(&ctx.region)[0].0.clone(),
    };
    if zones::zone_id(&ctx.region, &zone).is_none() {
        let names: Vec<String> = zones::zones(&ctx.region)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        return Err(invalid(format!(
            "Value ({zone}) for parameter availabilityZone is invalid. Subnets can currently only be created in the following availability zones: {}.",
            names.join(", ")
        )));
    }
    let subnet = make(ctx, vpc_id, cidr, &zone, false, ctx.new_tags(&SUBNET))?;
    Ok(json!({ "subnet": subnet }))
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(
        ctx,
        &SUBNET,
        "SubnetId",
        &[
            ("cidr", "cidrBlock"),
            ("default-for-az", "defaultForAz"),
            ("availabilityZone", "availabilityZone"),
        ],
        |subnet| subnet,
    )
    .map(|mut reply| {
        // Each network interface in a subnet takes one of its addresses.
        let enis = ctx.all(&NETWORK_INTERFACE).unwrap_or_default();
        for subnet in reply["subnetSet"].as_array_mut().into_iter().flatten() {
            let used = enis
                .iter()
                .filter(|e| e["subnetId"] == subnet["subnetId"])
                .count() as u64;
            let free = subnet["availableIpAddressCount"].as_u64().unwrap_or(0);
            subnet["availableIpAddressCount"] = json!(free.saturating_sub(used));
        }
        reply
    })
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("SubnetId")?;
    ctx.find(&SUBNET, id)?;
    if ctx
        .all(&NETWORK_INTERFACE)?
        .iter()
        .any(|eni| eni["subnetId"] == id)
    {
        return Err(super::in_use(format!(
            "The subnet '{id}' has dependencies and cannot be deleted."
        )));
    }
    route_tables::forget_subnet(ctx, id)?;
    vpcs::dissociate_acl(ctx, id)?;
    ctx.remove(id)?;
    Ok(done())
}

pub fn modify_attribute(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("SubnetId")?;
    let mut subnet = ctx.find(&SUBNET, id)?;
    let flags = [
        ("MapPublicIpOnLaunch", "mapPublicIpOnLaunch"),
        ("AssignIpv6AddressOnCreation", "assignIpv6AddressOnCreation"),
        ("EnableDns64", "enableDns64"),
        ("MapCustomerOwnedIpOnLaunch", "mapCustomerOwnedIpOnLaunch"),
    ];
    for (param, field) in flags {
        if let Some(value) = ctx.fields.flag(&format!("{param}.Value")) {
            subnet[field] = json!(value);
        }
    }
    let options = [
        (
            "EnableResourceNameDnsARecordOnLaunch",
            "enableResourceNameDnsARecord",
        ),
        (
            "EnableResourceNameDnsAAAARecordOnLaunch",
            "enableResourceNameDnsAAAARecord",
        ),
    ];
    for (param, field) in options {
        if let Some(value) = ctx.fields.flag(&format!("{param}.Value")) {
            subnet["privateDnsNameOptionsOnLaunch"][field] = json!(value);
        }
    }
    if let Some(kind) = ctx.fields.get("PrivateDnsHostnameTypeOnLaunch") {
        if !matches!(kind, "ip-name" | "resource-name") {
            return Err(invalid(format!(
                "Value ({kind}) for parameter privateDnsHostnameTypeOnLaunch is invalid"
            )));
        }
        subnet["privateDnsNameOptionsOnLaunch"]["hostnameType"] = json!(kind);
    }
    ctx.put(id, &subnet)?;
    Ok(done())
}
