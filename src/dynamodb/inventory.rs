//! Tables as the web console lists them, and a table's first items,
//! looked at without changing anything.

use serde_json::{Value, json};

use crate::clock;
use crate::service::{Item, Listing};
use crate::store::Store;
use crate::tables::records::{self, Keep};
use crate::tables::value::item_to_json;

/// How many items the console shows of a table.
const SHOWN: usize = 100;

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    let db = store.db();
    let mut items = Vec::new();
    for name in records::names(&db).map_err(|e| format!("{e:?}"))? {
        let (schema, created) = records::load(&db, &name).map_err(|e| format!("{e:?}"))?;
        let (count, size) = records::stats(&db, &name).map_err(|e| format!("{e:?}"))?;
        let key = |part: &records::KeyPart| format!("{} ({})", part.name, part.kind);
        let indexes: Vec<Value> = schema
            .indexes
            .iter()
            .map(|i| {
                json!({
                    "name": i.name,
                    "kind": if i.global { "global" } else { "local" },
                    "partition_key": key(&i.hash),
                    "sort_key": i.range.as_ref().map(key),
                    "keeps": match &i.keep {
                        Keep::All => "all attributes".to_owned(),
                        Keep::KeysOnly => "keys only".to_owned(),
                        Keep::Include(names) => format!("keys and {}", names.join(", ")),
                    },
                })
            })
            .collect();
        items.push(Item {
            cells: vec![
                name.clone(),
                "Active".to_owned(),
                key(&schema.hash),
                schema.range.as_ref().map(key).unwrap_or_else(|| "-".into()),
                schema.indexes.len().to_string(),
                count.to_string(),
                readable_size(size),
                capacity_mode(&schema.details),
            ],
            detail: json!({
                "name": name,
                "partition_key": key(&schema.hash),
                "sort_key": schema.range.as_ref().map(key),
                "items": count,
                "size_bytes": size,
                "indexes": indexes,
                "expiry_attribute": schema.expiry,
                "billing": schema.details["billing"],
                "tags": schema.details["tags"],
                "created": clock::iso8601_millis(created),
            }),
        });
    }
    Ok(vec![Listing {
        title: "Tables",
        columns: &[
            "Name",
            "Status",
            "Partition key",
            "Sort key",
            "Indexes",
            "Items",
            "Size",
            "Capacity mode",
        ],
        items,
    }])
}

/// `2.4 KB`, as the console shows sizes.
fn readable_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `On-demand`, or `Provisioned (5/5)` with its read and write units.
fn capacity_mode(details: &Value) -> String {
    if details["billing"].as_str() == Some("PAY_PER_REQUEST") {
        "On-demand".to_owned()
    } else {
        let units = |k: &str| details[k].as_i64().unwrap_or(0);
        format!("Provisioned ({}/{})", units("read"), units("write"))
    }
}

/// `<table>/items`: the table's first items, in key order.
pub fn browse(store: &Store, path: &str) -> Result<Value, String> {
    let (table, what) = path.split_once('/').unwrap_or((path, ""));
    if what != "items" {
        return Err(format!("nothing at {path}: try <table>/items"));
    }
    let db = store.db();
    records::load(&db, table).map_err(|e| format!("{e:?}"))?;
    let found = records::scan(&db, table, None, None, SHOWN).map_err(|e| format!("{e:?}"))?;
    Ok(json!({
        "table": table,
        "items": found.iter().map(item_to_json).collect::<Vec<_>>(),
    }))
}
