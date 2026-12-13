//! Functions and layers as the web console lists them, with how many
//! environments each function has running.

use serde_json::json;

use super::records::{self, FUNCTION, LAYER, public};
use crate::functions::pool::Pool;
use crate::service::{Item, Listing};
use crate::store::Store;

pub fn inventory(store: &Store, pool: &Pool) -> Result<Vec<Listing>, String> {
    let db = store.db();
    let functions = records::everywhere(&db, FUNCTION).map_err(|e| e.to_string())?;
    let layers = records::everywhere(&db, LAYER).map_err(|e| e.to_string())?;
    drop(db);
    let functions = functions
        .into_iter()
        .map(|(region, name, config)| {
            let (running, busy) = pool.count(&super::group(&region, &name));
            Item {
                cells: vec![
                    name.clone(),
                    region.clone(),
                    config["Runtime"]
                        .as_str()
                        .or(config["_image"].as_str())
                        .unwrap_or_default()
                        .to_owned(),
                    config["State"].as_str().unwrap_or_default().to_owned(),
                    format!("{} MB", config["MemorySize"].as_u64().unwrap_or(128)),
                    format!("{running} ({busy} busy)"),
                    config["LastModified"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ],
                detail: json!({
                    "configuration": public(&config),
                    "environments": running,
                    "busy": busy,
                    "logGroup": config["LoggingConfig"]["LogGroup"],
                }),
            }
        })
        .collect();
    let layers = layers
        .into_iter()
        .map(|(region, id, body)| Item {
            cells: vec![
                id.rsplit_once(':')
                    .map_or(id.as_str(), |(n, _)| n)
                    .to_owned(),
                region,
                body["Version"].to_string(),
                body["Content"]["CodeSize"].to_string(),
                body["CreatedDate"].as_str().unwrap_or_default().to_owned(),
            ],
            detail: public(&body),
        })
        .collect();
    Ok(vec![
        Listing {
            title: "Functions",
            columns: &[
                "Name",
                "Region",
                "Runtime",
                "State",
                "Memory",
                "Environments",
                "Last modified",
            ],
            items: functions,
        },
        Listing {
            title: "Layers",
            columns: &["Name", "Region", "Version", "Size", "Created"],
            items: layers,
        },
    ])
}
