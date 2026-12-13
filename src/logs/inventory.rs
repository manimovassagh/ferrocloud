//! Log groups as the web console lists them, and `<region>/<group>`: a
//! group's newest lines.

use serde_json::{Value, json};

use crate::clock;
use crate::journal::records;
use crate::service::{Item, Listing};
use crate::store::Store;

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    let db = store.db();
    let mut items = Vec::new();
    for region in records::regions(&db).map_err(|e| format!("{e:?}"))? {
        for group in records::groups(&db, &region, "", None).map_err(|e| format!("{e:?}"))? {
            let streams =
                records::streams(&db, &region, &group.name, "").map_err(|e| format!("{e:?}"))?;
            let last = streams.iter().filter_map(|s| s.last_event).max();
            items.push(Item {
                cells: vec![
                    group.name.clone(),
                    region.clone(),
                    group
                        .retention
                        .map_or("Never expire".to_owned(), |d| format!("{d} days")),
                    streams.len().to_string(),
                    group.bytes.to_string(),
                    last.map(clock::iso8601_millis).unwrap_or_default(),
                ],
                detail: json!({
                    "name": group.name,
                    "region": region,
                    "created": clock::iso8601_millis(group.created),
                    "retentionInDays": group.retention,
                    "class": group.class,
                    "storedBytes": group.bytes,
                    "metricFilters": group.filters,
                    "tags": group.tags,
                    "streams": streams.iter().map(|s| json!({
                        "name": s.name,
                        "lastEvent": s.last_event.map(clock::iso8601_millis),
                        "storedBytes": s.bytes,
                    })).collect::<Vec<_>>(),
                    "browse": format!("{region}/{}", group.name),
                }),
            });
        }
    }
    Ok(vec![Listing {
        title: "Log groups",
        columns: &[
            "Name",
            "Region",
            "Retention",
            "Streams",
            "Stored bytes",
            "Last event",
        ],
        items,
    }])
}

/// `<region>/<group>`: the group's newest 500 lines, newest first.
pub fn browse(store: &Store, path: &str) -> Result<Value, String> {
    let (region, group) = path
        .split_once('/')
        .ok_or("browse a group as <region>/<group>")?;
    let db = store.db();
    let lines = records::latest(&db, region, group, 500).map_err(|e| format!("{e:?}"))?;
    Ok(json!({
        "group": group,
        "events": lines.iter().map(|e| json!({
            "stream": e.stream,
            "timestamp": e.at,
            "time": clock::iso8601_millis(e.at),
            "message": e.message,
        })).collect::<Vec<_>>(),
    }))
}
