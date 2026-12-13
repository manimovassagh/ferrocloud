//! Lambda's records in SQLite: each one JSON in the API's own shape,
//! fields starting with `_` kept for ferrocloud alone, by region, kind
//! and ID.
//!
//! - `function`: a function at `$LATEST`, by its name;
//! - `version`: a version published, `name:3`;
//! - `alias`: `name:live`;
//! - `url`: a function URL's settings, `name` or `name:live`;
//! - `layer`: a layer's version, `layer:2`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::store::Store;

pub const FUNCTION: &str = "function";
pub const VERSION: &str = "version";
pub const ALIAS: &str = "alias";
pub const URL: &str = "url";
pub const LAYER: &str = "layer";

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS lambda_records (
                region TEXT NOT NULL,
                kind TEXT NOT NULL,
                id TEXT NOT NULL,
                body TEXT NOT NULL,
                PRIMARY KEY (region, kind, id)
            );",
        )
        .map_err(|e| e.to_string())
}

pub fn get(db: &Connection, region: &str, kind: &str, id: &str) -> rusqlite::Result<Option<Value>> {
    let body: Option<String> = db
        .query_row(
            "SELECT body FROM lambda_records WHERE region = ?1 AND kind = ?2 AND id = ?3",
            params![region, kind, id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(body.and_then(|b| serde_json::from_str(&b).ok()))
}

/// Keeps it, replacing what's there.
pub fn put(
    db: &Connection,
    region: &str,
    kind: &str,
    id: &str,
    body: &Value,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO lambda_records (region, kind, id, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (region, kind, id) DO UPDATE SET body = ?4",
        params![region, kind, id, body.to_string()],
    )?;
    Ok(())
}

/// Keeps it unless one is there already; gives back whether it did.
pub fn add(
    db: &Connection,
    region: &str,
    kind: &str,
    id: &str,
    body: &Value,
) -> rusqlite::Result<bool> {
    let made = db.execute(
        "INSERT OR IGNORE INTO lambda_records (region, kind, id, body) VALUES (?1, ?2, ?3, ?4)",
        params![region, kind, id, body.to_string()],
    )?;
    Ok(made == 1)
}

pub fn delete(db: &Connection, region: &str, kind: &str, id: &str) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "DELETE FROM lambda_records WHERE region = ?1 AND kind = ?2 AND id = ?3",
        params![region, kind, id],
    )? > 0)
}

/// Those of a kind whose IDs start with `prefix`, in ID order.
pub fn list(
    db: &Connection,
    region: &str,
    kind: &str,
    prefix: &str,
) -> rusqlite::Result<Vec<(String, Value)>> {
    let mut statement = db.prepare(
        "SELECT id, body FROM lambda_records WHERE region = ?1 AND kind = ?2 AND substr(id, 1, ?4) = ?3 ORDER BY id",
    )?;
    let rows = statement
        .query_map(params![region, kind, prefix, prefix.len() as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, body)| Some((id, serde_json::from_str(&body).ok()?)))
        .collect())
}

/// Every one of a kind, in every region: (region, ID, body).
pub fn everywhere(db: &Connection, kind: &str) -> rusqlite::Result<Vec<(String, String, Value)>> {
    let mut statement = db.prepare(
        "SELECT region, id, body FROM lambda_records WHERE kind = ?1 ORDER BY region, id",
    )?;
    let rows = statement
        .query_map(params![kind], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(region, id, body)| Some((region, id, serde_json::from_str(&body).ok()?)))
        .collect())
}

/// Removes everything of a function's: its versions, aliases and URLs.
pub fn delete_function(db: &Connection, region: &str, name: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM lambda_records WHERE region = ?1 AND (
            (kind = 'function' AND id = ?2)
            OR (kind IN ('version', 'alias', 'url') AND (id = ?2 OR substr(id, 1, ?3) = ?2 || ':'))
         )",
        params![region, name, name.len() as i64 + 1],
    )?;
    Ok(())
}

/// A record without the fields kept for ferrocloud alone.
pub fn public(body: &Value) -> Value {
    match body {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| !k.starts_with('_'))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_lists_and_deletes() {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        let db = store.db();
        assert!(add(&db, "r", FUNCTION, "f", &json!({"a": 1})).unwrap());
        assert!(!add(&db, "r", FUNCTION, "f", &json!({"a": 2})).unwrap());
        put(&db, "r", VERSION, "f:1", &json!({"v": 1})).unwrap();
        put(&db, "r", VERSION, "ff:1", &json!({"v": 1})).unwrap();
        put(&db, "r", ALIAS, "f:live", &json!({"_x": 1, "Name": "live"})).unwrap();
        assert_eq!(list(&db, "r", VERSION, "f:").unwrap().len(), 1);
        assert_eq!(
            public(&get(&db, "r", ALIAS, "f:live").unwrap().unwrap()),
            json!({"Name": "live"})
        );
        delete_function(&db, "r", "f").unwrap();
        assert!(get(&db, "r", FUNCTION, "f").unwrap().is_none());
        assert!(get(&db, "r", ALIAS, "f:live").unwrap().is_none());
        assert!(get(&db, "r", VERSION, "ff:1").unwrap().is_some());
    }
}
