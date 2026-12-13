//! Where things are: the regions, each region's availability zones, and
//! the account's attributes, as SDKs and Terraform ask for them.

use serde_json::{Value, json};

use super::filters::matches;
use super::{Ctx, defaults};
use crate::protocol::Fault;

/// The regions there are, as `DescribeRegions` lists them.
pub const REGIONS: &[&str] = &[
    "us-east-1",
    "us-east-2",
    "us-west-1",
    "us-west-2",
    "ca-central-1",
    "eu-central-1",
    "eu-west-1",
    "eu-west-2",
    "eu-west-3",
    "eu-north-1",
    "eu-south-1",
    "ap-south-1",
    "ap-northeast-1",
    "ap-northeast-2",
    "ap-northeast-3",
    "ap-southeast-1",
    "ap-southeast-2",
    "sa-east-1",
    "me-central-1",
    "af-south-1",
];

/// The letters of a region's zones: three in each.
pub const ZONE_LETTERS: &[char] = &['a', 'b', 'c'];

/// A region's zones: `us-east-1a`, with IDs like `use1-az1`.
pub fn zones(region: &str) -> Vec<(String, String)> {
    let short = short_name(region);
    ZONE_LETTERS
        .iter()
        .enumerate()
        .map(|(i, letter)| (format!("{region}{letter}"), format!("{short}-az{}", i + 1)))
        .collect()
}

/// The zone ID AWS gives a zone's name, if it's one of the region's.
pub fn zone_id(region: &str, zone: &str) -> Option<String> {
    zones(region)
        .into_iter()
        .find(|(name, _)| name == zone)
        .map(|(_, id)| id)
}

/// The zone's name for a zone ID.
pub fn zone_name(region: &str, id: &str) -> Option<String> {
    zones(region)
        .into_iter()
        .find(|(_, zone_id)| zone_id == id)
        .map(|(name, _)| name)
}

/// A region as zone IDs write it: `us-east-1` is `use1`,
/// `ap-southeast-2` is `apse2`.
fn short_name(region: &str) -> String {
    let mut parts = region.split('-');
    let area = parts.next().unwrap_or_default();
    let mut out = area.to_owned();
    for part in parts {
        out.push_str(match part {
            "east" => "e",
            "west" => "w",
            "north" => "n",
            "south" => "s",
            "central" => "c",
            "northeast" => "ne",
            "northwest" => "nw",
            "southeast" => "se",
            "southwest" => "sw",
            other => other,
        });
    }
    out
}

pub fn describe_availability_zones(ctx: &Ctx) -> Result<Value, Fault> {
    let names = ctx.fields.values("ZoneName");
    let ids = ctx.fields.values("ZoneId");
    let filters = ctx.fields.filters();
    let zones: Vec<Value> = zones(&ctx.region)
        .into_iter()
        .filter(|(name, id)| {
            (names.is_empty() || names.contains(name)) && (ids.is_empty() || ids.contains(id))
        })
        .map(|(name, id)| {
            json!({
                "zoneState": "available",
                "optInStatus": "opt-in-not-required",
                "messageSet": [],
                "regionName": ctx.region,
                "zoneName": name,
                "zoneId": id,
                "groupName": ctx.region,
                "networkBorderGroup": ctx.region,
                "zoneType": "availability-zone",
            })
        })
        .filter(|zone| {
            matches(
                zone,
                &filters,
                &[("state", "zoneState"), ("region-name", "regionName")],
            )
        })
        .collect();
    Ok(json!({ "availabilityZoneInfo": zones }))
}

pub fn describe_regions(ctx: &Ctx) -> Result<Value, Fault> {
    let names = ctx.fields.values("RegionName");
    let filters = ctx.fields.filters();
    let regions: Vec<Value> = REGIONS
        .iter()
        .filter(|name| names.is_empty() || names.iter().any(|n| n == *name))
        .map(|name| {
            json!({
                "regionName": name,
                "regionEndpoint": format!("ec2.{name}.amazonaws.com"),
                "optInStatus": "opt-in-not-required",
            })
        })
        .filter(|region| matches(region, &filters, &[("endpoint", "regionEndpoint")]))
        .collect();
    Ok(json!({ "regionInfo": regions }))
}

pub fn describe_account_attributes(ctx: &Ctx) -> Result<Value, Fault> {
    let default_vpc = defaults::default_vpc_id(ctx)?.unwrap_or_else(|| "none".to_owned());
    let wanted = ctx.fields.values("AttributeName");
    let attributes: Vec<Value> = [
        ("supported-platforms", vec!["VPC".to_owned()]),
        ("default-vpc", vec![default_vpc]),
        ("max-instances", vec!["20".to_owned()]),
        ("vpc-max-security-groups-per-interface", vec!["5".to_owned()]),
        ("max-elastic-ips", vec!["5".to_owned()]),
        ("vpc-max-elastic-ips", vec!["5".to_owned()]),
    ]
    .into_iter()
    .filter(|(name, _)| wanted.is_empty() || wanted.iter().any(|w| w == name))
    .map(|(name, values)| {
        json!({
            "attributeName": name,
            "attributeValueSet": values.iter().map(|v| json!({"attributeValue": v})).collect::<Vec<_>>(),
        })
    })
    .collect();
    Ok(json!({ "accountAttributeSet": attributes }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_zones_as_aws_does() {
        assert_eq!(
            zones("us-east-1")[0],
            ("us-east-1a".to_owned(), "use1-az1".to_owned())
        );
        assert_eq!(zones("ap-southeast-2")[2].1, "apse2-az3");
        assert_eq!(zones("eu-central-1")[1].1, "euc1-az2");
        assert_eq!(
            zone_id("us-east-1", "us-east-1b").as_deref(),
            Some("use1-az2")
        );
        assert_eq!(zone_id("us-east-1", "us-east-1z"), None);
        assert_eq!(
            zone_name("eu-west-1", "euw1-az3").as_deref(),
            Some("eu-west-1c")
        );
    }
}
