//! Metrics, alarms and dashboards as the web console lists them, and
//! `monitoring/<service>`: a service's requests, errors and latency per
//! minute, for the console's Monitoring view.

use serde_json::{Value, json};

use super::records;
use crate::clock;
use crate::metrics::records as metric_records;
use crate::metrics::statistics::buckets;
use crate::service::{Item, Listing};
use crate::store::Store;

/// How far back the Monitoring view looks, in seconds.
const MONITORED: u64 = 3 * 3600;

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    let metrics = metric_records::series(store, None, None, &[], None)?
        .into_iter()
        .map(|s| {
            let dimensions: Vec<String> = s
                .dimensions
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            Item {
                cells: vec![
                    s.namespace.clone(),
                    s.name.clone(),
                    dimensions.join(", "),
                    clock::iso8601(s.last),
                ],
                detail: json!({
                    "namespace": s.namespace,
                    "name": s.name,
                    "dimensions": dimensions,
                    "unit": s.unit,
                    "last": clock::iso8601(s.last),
                }),
            }
        })
        .collect();
    let alarms = records::alarms(store)?
        .into_iter()
        .map(|a| {
            let metric = a
                .config
                .get("MetricName")
                .and_then(Value::as_str)
                .unwrap_or("(metric math)")
                .to_owned();
            Item {
                cells: vec![a.name.clone(), a.state.clone(), metric, a.reason.clone()],
                detail: json!({
                    "name": a.name,
                    "state": a.state,
                    "reason": a.reason,
                    "settings": a.config,
                    "updated": clock::iso8601_millis(a.state_updated),
                    "tags": a.tags,
                }),
            }
        })
        .collect();
    let dashboards = records::dashboards(store)?
        .into_iter()
        .map(|d| Item {
            cells: vec![
                d.name.clone(),
                d.body.len().to_string(),
                clock::iso8601_millis(d.modified),
            ],
            detail: json!({
                "name": d.name,
                "body": serde_json::from_str::<Value>(&d.body).unwrap_or(Value::Null),
                "modified": clock::iso8601_millis(d.modified),
            }),
        })
        .collect();
    Ok(vec![
        Listing {
            title: "Metrics",
            columns: &["Namespace", "Name", "Dimensions", "Last data"],
            items: metrics,
        },
        Listing {
            title: "Alarms",
            columns: &["Name", "State", "Metric", "Reason"],
            items: alarms,
        },
        Listing {
            title: "Dashboards",
            columns: &["Name", "Size", "Last modified"],
            items: dashboards,
        },
    ])
}

/// `monitoring/<service>`: Requests and Errors (sums) and Latency
/// (average) per minute over the last hours.
pub fn browse(store: &Store, path: &str) -> Result<Value, String> {
    let Some(service) = path.strip_prefix("monitoring/").filter(|s| !s.is_empty()) else {
        return Err(format!("nothing at {path}: try monitoring/<service>"));
    };
    let now = clock::now();
    let from = now.saturating_sub(MONITORED);
    let mut out = serde_json::Map::new();
    for (name, stat) in [
        ("Requests", "Sum"),
        ("Errors", "Sum"),
        ("Latency", "Average"),
    ] {
        let dimensions = [("Service".to_owned(), service.to_owned())];
        let points = match metric_records::find(store, "ferrocloud", name, &dimensions)? {
            Some(series) => metric_records::points(store, series.id, from - from % 60, now + 1)?,
            None => Vec::new(),
        };
        let values: Vec<Value> = buckets(&points, 60)
            .into_iter()
            .filter_map(|b| {
                b.stat(stat)
                    .map(|v| json!({ "time": clock::iso8601(b.start), "value": v }))
            })
            .collect();
        out.insert(name.to_owned(), Value::Array(values));
    }
    Ok(json!({ "service": service, "period": 60, "from": clock::iso8601(from), "metrics": out }))
}
