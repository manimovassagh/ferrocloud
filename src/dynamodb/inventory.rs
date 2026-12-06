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
                key(&schema.hash),
                schema.range.as_ref().map(key).unwrap_or_else(|| "-".into()),
                count.to_string(),
                size.to_string(),
                clock::iso8601_millis(created),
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
            "Partition key",
            "Sort key",
            "Items",
            "Size (bytes)",
            "Created",
        ],
        items,
    }])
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
