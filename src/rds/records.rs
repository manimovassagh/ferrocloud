//! What RDS keeps beside the databases core: subnet and parameter groups,
//! and tags on anything by its ARN.

use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::store::Store;

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS rds_groups (
                kind  TEXT NOT NULL,
                name  TEXT NOT NULL,
                body  TEXT NOT NULL,
                PRIMARY KEY (kind, name)
            );
            CREATE TABLE IF NOT EXISTS rds_tags (
                arn   TEXT NOT NULL,
                key   TEXT NOT NULL,
                value TEXT NOT NULL,
                PRIMARY KEY (arn, key)
            );",
        )
        .map_err(|e| e.to_string())
}

/// A group's kinds.
pub const SUBNET_GROUP: &str = "subnet";
pub const PARAMETER_GROUP: &str = "parameter";

/// Adds a group; false when one of that name is there.
pub fn add_group(store: &Store, kind: &str, name: &str, body: &Value) -> Result<bool, String> {
    store
        .db()
        .execute(
            "INSERT OR IGNORE INTO rds_groups (kind, name, body) VALUES (?1, ?2, ?3)",
            params![kind, name, body.to_string()],
        )
        .map(|n| n > 0)
        .map_err(|e| e.to_string())
}

pub fn put_group(store: &Store, kind: &str, name: &str, body: &Value) -> Result<(), String> {
    store
        .db()
        .execute(
            "INSERT OR REPLACE INTO rds_groups (kind, name, body) VALUES (?1, ?2, ?3)",
            params![kind, name, body.to_string()],
        )
        .map(drop)
        .map_err(|e| e.to_string())
}

pub fn group(store: &Store, kind: &str, name: &str) -> Result<Option<Value>, String> {
    store
        .db()
        .query_row(
            "SELECT body FROM rds_groups WHERE kind = ?1 AND name = ?2",
            params![kind, name],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map(|body| body.and_then(|b| serde_json::from_str(&b).ok()))
        .map_err(|e| e.to_string())
}

pub fn groups(store: &Store, kind: &str) -> Result<Vec<Value>, String> {
    let db = store.db();
    let mut query = db
        .prepare("SELECT body FROM rds_groups WHERE kind = ?1 ORDER BY name")
        .map_err(|e| e.to_string())?;
    let bodies: Vec<String> = query
        .query_map([kind], |row| row.get(0))
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())?;
    Ok(bodies
        .iter()
        .filter_map(|b| serde_json::from_str(b).ok())
        .collect())
}

pub fn remove_group(store: &Store, kind: &str, name: &str) -> Result<bool, String> {
    store
        .db()
        .execute(
            "DELETE FROM rds_groups WHERE kind = ?1 AND name = ?2",
            params![kind, name],
        )
        .map(|n| n > 0)
        .map_err(|e| e.to_string())
}

pub fn tags(store: &Store, arn: &str) -> Result<Vec<(String, String)>, String> {
    let db = store.db();
    let mut query = db
        .prepare("SELECT key, value FROM rds_tags WHERE arn = ?1 ORDER BY key")
        .map_err(|e| e.to_string())?;
    query
        .query_map([arn], |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())
}

pub fn add_tags(store: &Store, arn: &str, tags: &[(String, String)]) -> Result<(), String> {
    let db = store.db();
    for (key, value) in tags {
        db.execute(
            "INSERT OR REPLACE INTO rds_tags (arn, key, value) VALUES (?1, ?2, ?3)",
            params![arn, key, value],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn remove_tags(store: &Store, arn: &str, keys: &[String]) -> Result<(), String> {
    let db = store.db();
    for key in keys {
        db.execute(
            "DELETE FROM rds_tags WHERE arn = ?1 AND key = ?2",
            params![arn, key],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// All of a resource's tags gone, with it.
pub fn forget(store: &Store, arn: &str) -> Result<(), String> {
    store
        .db()
        .execute("DELETE FROM rds_tags WHERE arn = ?1", [arn])
        .map(drop)
        .map_err(|e| e.to_string())
}
