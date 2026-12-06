//! Parameters as the web console lists them. A `SecureString`'s value
//! isn't shown.

use serde_json::json;

use super::SPACE;
use crate::clock;
use crate::secrets::records::{self, Secret};
use crate::service::{Item, Listing};
use crate::store::Store;

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    let now = clock::now_millis();
    let mut items = Vec::new();
    for entry in records::list(store, SPACE, now).map_err(|e| format!("{e:?}"))? {
        let versions =
            records::versions(store, SPACE, &entry.name).map_err(|e| format!("{e:?}"))?;
        let Some(latest) = versions.first() else {
            continue;
        };
        let kind = latest.details["type"].as_str().unwrap_or("String");
        let value = match (&latest.value, kind) {
            (_, "SecureString") => "••••••".to_owned(),
            (Secret::Text(text), _) => text.clone(),
            (Secret::Bytes(bytes), _) => String::from_utf8_lossy(bytes).into_owned(),
        };
        items.push(Item {
            cells: vec![
                entry.name.clone(),
                kind.to_owned(),
                value,
                latest.number.to_string(),
                clock::iso8601_millis(latest.created),
            ],
            detail: json!({
                "name": entry.name,
                "type": kind,
                "description": latest.details["description"],
                "tier": latest.details["tier"],
                "tags": entry.details["tags"],
                "versions": versions
                    .iter()
                    .map(|v| json!({
                        "version": v.number,
                        "labels": v.labels,
                        "changed": clock::iso8601_millis(v.created),
                    }))
                    .collect::<Vec<_>>(),
            }),
        });
    }
    Ok(vec![Listing {
        title: "Parameters",
        columns: &["Name", "Type", "Value", "Version", "Last changed"],
        items,
    }])
}
