//! What RDS holds, as the web console lists it, and the `AWS/RDS` metrics
//! measured from each server's container.

use serde_json::json;

use super::records;
use crate::clock;
use crate::databases::records as core;
use crate::databases::{AVAILABLE, Kind};
use crate::metrics::Datum;
use crate::service::{Item, Listing};
use crate::store::Store;

/// An instance's endpoint for people: `localhost:54321`, or what it's
/// waiting for.
fn endpoint(host: &str, port: Option<u16>) -> String {
    port.map_or_else(|| "-".to_owned(), |port| format!("{host}:{port}"))
}

pub fn inventory(store: &Store, host: &str) -> Result<Vec<Listing>, String> {
    let databases = core::databases(store).map_err(|e| format!("{e:?}"))?;
    let items = databases
        .iter()
        .map(|db| {
            let kind = Kind::of(&db.engine).unwrap_or(Kind::Postgres);
            let tags = records::tags(store, &db.resource).unwrap_or_default();
            Item {
                cells: vec![
                    db.id.clone(),
                    format!("{} {}", kind.title(), db.version),
                    db.status.clone(),
                    endpoint(host, db.host_port),
                    db.details["class"].as_str().unwrap_or_default().to_owned(),
                ],
                detail: json!({
                    "DBInstanceIdentifier": db.id,
                    "DBInstanceArn": db.resource,
                    "Engine": db.engine,
                    "EngineVersion": db.version,
                    "DBInstanceStatus": db.status,
                    "Note": db.note,
                    "MasterUsername": db.user,
                    "DBName": db.database,
                    "Endpoint": db.host_port.map(|port| json!({ "Address": host, "Port": port })),
                    "FromContainers": { "Address": db.id, "Port": kind.port(), "Network": crate::engine::NETWORK },
                    "Container": crate::databases::Runner::container(&db.id),
                    "Image": kind.image(kind.release_of(&db.version), &std::env::var("FERROCLOUD_IMAGE_REGISTRY").unwrap_or_default()),
                    "DBInstanceClass": db.details["class"],
                    "AllocatedStorage": db.details["storage"],
                    "MasterUserSecret": db.details["secret_arn"],
                    "InstanceCreateTime": clock::iso8601_millis(db.created),
                    "Stats": db.stats,
                    "Tags": tags.iter().map(|(k, v)| json!({ "Key": k, "Value": v })).collect::<Vec<_>>(),
                }),
            }
        })
        .collect();
    let snapshots = core::snapshots(store).map_err(|e| format!("{e:?}"))?;
    let snapshot_items = snapshots
        .iter()
        .filter(|s| s.status != crate::databases::DELETING)
        .map(|s| Item {
            cells: vec![
                s.id.clone(),
                s.database.clone(),
                s.status.clone(),
                clock::iso8601_millis(s.created),
            ],
            detail: json!({
                "DBSnapshotIdentifier": s.id,
                "DBSnapshotArn": s.resource,
                "DBInstanceIdentifier": s.database,
                "Engine": s.engine,
                "EngineVersion": s.version,
                "Status": s.status,
                "SnapshotCreateTime": clock::iso8601_millis(s.created),
                "Failure": s.details["failure"],
            }),
        })
        .collect();
    Ok(vec![
        Listing {
            title: "Databases",
            columns: &["Identifier", "Engine", "Status", "Endpoint", "Class"],
            items,
        },
        Listing {
            title: "Snapshots",
            columns: &["Snapshot", "Database", "Status", "Created"],
            items: snapshot_items,
        },
    ])
}

/// `AWS/RDS` metrics of each running instance, from its last measure.
pub fn gauges(store: &Store, now: u64) -> Vec<Datum> {
    let Ok(databases) = core::databases(store) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for db in databases {
        let stats = &db.stats;
        // Only fresh measures of one that's running.
        let fresh = stats["at"]
            .as_u64()
            .is_some_and(|at| at / 1000 + 120 >= now);
        if db.status != AVAILABLE || !fresh {
            continue;
        }
        let number = |key: &str| stats[key].as_f64();
        let storage = db.details["storage"].as_f64().unwrap_or(20.0) * 1024.0 * 1024.0 * 1024.0;
        let limit = number("memory_limit").unwrap_or_default();
        let values: [(&str, &str, Option<f64>); 9] = [
            ("CPUUtilization", "Percent", number("cpu")),
            ("DatabaseConnections", "Count", number("connections")),
            (
                "FreeableMemory",
                "Bytes",
                number("memory").map(|m| (limit - m).max(0.0)),
            ),
            (
                "FreeStorageSpace",
                "Bytes",
                number("size").map(|s| (storage - s).max(0.0)),
            ),
            (
                "NetworkReceiveThroughput",
                "Bytes/Second",
                number("network_in_rate"),
            ),
            (
                "NetworkTransmitThroughput",
                "Bytes/Second",
                number("network_out_rate"),
            ),
            ("ReadThroughput", "Bytes/Second", number("disk_read_rate")),
            (
                "WriteThroughput",
                "Bytes/Second",
                number("disk_written_rate"),
            ),
            ("DatabaseSize", "Bytes", number("size")),
        ];
        for (name, unit, value) in values {
            if let Some(value) = value {
                out.push(Datum::value(
                    "AWS/RDS",
                    name,
                    &[("DBInstanceIdentifier", &db.id)],
                    unit,
                    now,
                    value,
                ));
            }
        }
    }
    out
}
