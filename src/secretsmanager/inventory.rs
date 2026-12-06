//! Secrets as the web console lists them. Values aren't shown: the
//! console reads one with `GetSecretValue` when asked, so it shows in the
//! request log.

use serde_json::json;

use super::SPACE;
use crate::clock;
use crate::secrets::records;
use crate::service::{Item, Listing};
use crate::store::Store;

pub fn inventory(store: &Store) -> Result<Vec<Listing>, String> {
    let now = clock::now_millis();
    let mut items = Vec::new();
    for entry in records::list(store, SPACE, now).map_err(|e| format!("{e:?}"))? {
        let versions =
            records::versions(store, SPACE, &entry.name).map_err(|e| format!("{e:?}"))?;
        let state = match entry.goes_at {
            Some(at) => format!("Deleted on {}", clock::iso8601_millis(at)),
            None => "Active".to_owned(),
        };
        items.push(Item {
            cells: vec![
                entry.name.clone(),
                entry.details["description"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                versions.len().to_string(),
                state,
                clock::iso8601_millis(entry.changed),
            ],
            detail: json!({
                "name": entry.name,
                "arn": entry.details["arn"],
                "description": entry.details["description"],
                "kmsKeyId": entry.details["kms_key_id"],
                "tags": entry.details["tags"],
                "created": clock::iso8601_millis(entry.created),
                "changed": clock::iso8601_millis(entry.changed),
                "deletedOn": entry.goes_at.map(clock::iso8601_millis),
                "versions": versions
                    .iter()
                    .map(|v| json!({
                        "id": v.id,
                        "stages": v.labels,
                        "created": clock::iso8601_millis(v.created),
                    }))
                    .collect::<Vec<_>>(),
            }),
        });
    }
    Ok(vec![Listing {
        title: "Secrets",
        columns: &["Name", "Description", "Versions", "State", "Last changed"],
        items,
    }])
}
