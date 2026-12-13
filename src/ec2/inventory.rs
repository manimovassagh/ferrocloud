//! What EC2 holds, as the web console's Services menu, search and Home
//! list it. The console's own EC2 and VPC pages ask the API.

use serde_json::{Value, json};

use super::{
    INSTANCE, INTERNET_GATEWAY, KEY_PAIR, Kind, ROUTE_TABLE, SECURITY_GROUP, SUBNET, VPC,
    instances, records, types,
};
use crate::metrics::Datum;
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

/// What the console shows of an instance beyond EC2's own fields: its
/// container, the ports published for it, its user and its numbers.
fn with_ferrocloud(mut listing: Listing, store: &Store) -> Listing {
    let kept = records::everywhere(store, INSTANCE.name).unwrap_or_default();
    for item in &mut listing.items {
        let id = item.detail["instanceId"].clone();
        let Some((_, instance)) = kept.iter().find(|(_, i)| i["instanceId"] == id) else {
            continue;
        };
        item.detail["ferrocloud"] = json!({
            "container": super::runner::container(id.as_str().unwrap_or_default()),
            "ports": instance["_ports"],
            "user": instance["_user"],
            "stats": instance["_stats"],
            "note": instance["_note"],
        });
    }
    listing
}

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    Ok(vec![
        with_ferrocloud(
            listing(
                store,
                &INSTANCE,
                "Instances",
                &[
                    "Name",
                    "Instance ID",
                    "State",
                    "Type",
                    "Private IP",
                    "Region",
                ],
                |region, i| {
                    vec![
                        name(i),
                        text(&i["instanceId"]),
                        instances::state_of(i).to_owned(),
                        text(&i["instanceType"]),
                        text(&i["privateIpAddress"]),
                        region.to_owned(),
                    ]
                },
            )?,
            store,
        ),
        listing(
            store,
            &KEY_PAIR,
            "Key pairs",
            &["Name", "Key pair ID", "Type", "Fingerprint"],
            |_, k| {
                vec![
                    text(&k["keyName"]),
                    text(&k["keyPairId"]),
                    text(&k["keyType"]),
                    text(&k["keyFingerprint"]),
                ]
            },
        )?,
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

/// What running instances measure, for CloudWatch's `AWS/EC2`.
pub fn gauges(store: &Store, now: u64) -> Vec<Datum> {
    let Ok(all) = records::everywhere(store, INSTANCE.name) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (_, instance) in all {
        let stats = &instance["_stats"];
        // Only fresh measures of one that's running.
        let fresh = stats["at"]
            .as_u64()
            .is_some_and(|at| at / 1000 + 120 >= now);
        if instances::state_of(&instance) != instances::RUNNING || !fresh {
            continue;
        }
        let id = instance["instanceId"].as_str().unwrap_or_default();
        let vcpus = types::by_name(instance["instanceType"].as_str().unwrap_or_default())
            .map_or(1.0, |t| f64::from(t.vcpus));
        let number = |key: &str| stats[key].as_f64();
        // The engine counts a whole CPU as 100%; AWS counts all of them.
        let values: [(&str, &str, Option<f64>); 5] = [
            (
                "CPUUtilization",
                "Percent",
                number("cpu").map(|c| (c / vcpus).min(100.0)),
            ),
            ("NetworkIn", "Bytes", number("network_in")),
            ("NetworkOut", "Bytes", number("network_out")),
            ("EBSReadBytes", "Bytes", number("disk_read")),
            ("EBSWriteBytes", "Bytes", number("disk_written")),
        ];
        for (name, unit, value) in values {
            if let Some(value) = value {
                out.push(Datum::value(
                    "AWS/EC2",
                    name,
                    &[("InstanceId", id)],
                    unit,
                    now,
                    value,
                ));
            }
        }
    }
    out
}
