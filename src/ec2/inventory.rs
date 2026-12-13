//! What EC2 holds, as the web console's Services menu, search and Home
//! list it. The console's own EC2 and VPC pages ask the API.

use serde_json::Value;

use super::{INTERNET_GATEWAY, Kind, ROUTE_TABLE, SECURITY_GROUP, SUBNET, VPC, records};
use crate::service::{Item, Listing};
use crate::store::Store;

/// A resource's `Name` tag, or "-".
pub fn name(resource: &Value) -> String {
    resource["tagSet"]
        .as_array()
        .and_then(|tags| tags.iter().find(|t| t["key"] == "Name"))
        .and_then(|t| t["value"].as_str())
        .unwrap_or("-")
        .to_owned()
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "-".to_owned(),
        other => other.to_string(),
    }
}

fn listing(
    store: &Store,
    kind: &Kind,
    title: &'static str,
    columns: &'static [&'static str],
    cells: impl Fn(&str, &Value) -> Vec<String>,
) -> Result<Listing, String> {
    let items = records::everywhere(store, kind.name)?
        .into_iter()
        .map(|(region, resource)| {
            let mut detail = resource.clone();
            if let Value::Object(fields) = &mut detail {
                fields.retain(|k, _| !k.starts_with('_'));
                fields.insert("region".into(), Value::String(region.clone()));
            }
            Item {
                cells: cells(&region, &resource),
                detail,
            }
        })
        .collect();
    Ok(Listing {
        title,
        columns,
        items,
    })
}

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    Ok(vec![
        listing(
            store,
            &VPC,
            "VPCs",
            &["Name", "VPC ID", "IPv4 CIDR", "Default", "Region"],
            |region, v| {
                vec![
                    name(v),
                    text(&v["vpcId"]),
                    text(&v["cidrBlock"]),
                    if v["isDefault"] == true { "Yes" } else { "No" }.to_owned(),
                    region.to_owned(),
                ]
            },
        )?,
        listing(
            store,
            &SUBNET,
            "Subnets",
            &["Name", "Subnet ID", "VPC", "IPv4 CIDR", "Availability Zone"],
            |_, s| {
                vec![
                    name(s),
                    text(&s["subnetId"]),
                    text(&s["vpcId"]),
                    text(&s["cidrBlock"]),
                    text(&s["availabilityZone"]),
                ]
            },
        )?,
        listing(
            store,
            &SECURITY_GROUP,
            "Security groups",
            &["Name", "Group ID", "VPC", "Description"],
            |_, g| {
                vec![
                    text(&g["groupName"]),
                    text(&g["groupId"]),
                    text(&g["vpcId"]),
                    text(&g["groupDescription"]),
                ]
            },
        )?,
        listing(
            store,
            &INTERNET_GATEWAY,
            "Internet gateways",
            &["Name", "Gateway ID", "VPC"],
            |_, g| {
                vec![
                    name(g),
                    text(&g["internetGatewayId"]),
                    super::gateways::attached_to(g).unwrap_or("-").to_owned(),
                ]
            },
        )?,
        listing(
            store,
            &ROUTE_TABLE,
            "Route tables",
            &["Name", "Route table ID", "VPC", "Main", "Routes"],
            |_, t| {
                vec![
                    name(t),
                    text(&t["routeTableId"]),
                    text(&t["vpcId"]),
                    if super::route_tables::is_main(t) {
                        "Yes"
                    } else {
                        "No"
                    }
                    .to_owned(),
                    t["routeSet"].as_array().map_or(0, Vec::len).to_string(),
                ]
            },
        )?,
    ])
}
