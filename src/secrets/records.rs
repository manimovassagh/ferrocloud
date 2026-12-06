//! Named values with versions, in SQLite. Times are milliseconds since
//! 1970, passed in, so the rules can be tested without waiting.
//!
//! Each entry lives in a space (one per way in, so two APIs never see
//! each other's names) and has versions, numbered from 1. A label (such
//! as "current") is on at most one version of an entry at a time:
//! putting it on one takes it off the other. An entry can be marked to
//! go at a time, and is gone once that time passes.

use rusqlite::{OptionalExtension, Row, params};
use serde_json::Value;

use crate::store::Store;

/// What can go wrong, for each way in to word as its API does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No entry of that name.
    NoEntry(String),
    /// An entry of that name exists already.
    Exists(String),
    /// The entry has no such version.
    NoVersion(String),
    Internal(String),
}

impl From<rusqlite::Error> for Problem {
    fn from(e: rusqlite::Error) -> Self {
        Problem::Internal(e.to_string())
    }
}

/// A version's value: text, or bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Secret {
    Text(String),
    Bytes(Vec<u8>),
}

/// An entry, without its versions.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub created: u64,
    pub changed: u64,
    /// When it goes, if it's marked to.
    pub goes_at: Option<u64>,
    /// Whatever the way in keeps about it (a description, tags…).
    pub details: Value,
}

/// One version of an entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    /// Its ID, chosen by the way in (a UUID, or the number as text).
    pub id: String,
    pub number: i64,
    pub value: Secret,
    pub labels: Vec<String>,
    pub created: u64,
    /// Whatever the way in keeps about this version.
    pub details: Value,
}

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS secret_entries (
                space    TEXT NOT NULL,
                name     TEXT NOT NULL,
                created  INTEGER NOT NULL,
                changed  INTEGER NOT NULL,
                goes_at  INTEGER,
                details  TEXT NOT NULL,
                PRIMARY KEY (space, name)
            );
            CREATE TABLE IF NOT EXISTS secret_versions (
                space    TEXT NOT NULL,
                name     TEXT NOT NULL,
                id       TEXT NOT NULL,
                number   INTEGER NOT NULL,
                text     TEXT,
                bytes    BLOB,
                labels   TEXT NOT NULL,
                created  INTEGER NOT NULL,
                details  TEXT NOT NULL,
                PRIMARY KEY (space, name, id)
            );",
        )
        .map_err(|e| e.to_string())
}

fn entry(row: &Row) -> rusqlite::Result<Entry> {
    let details: String = row.get(4)?;
    Ok(Entry {
        name: row.get(0)?,
        created: row.get(1)?,
        changed: row.get(2)?,
        goes_at: row.get(3)?,
        details: serde_json::from_str(&details).unwrap_or(Value::Null),
    })
}

fn version(row: &Row) -> rusqlite::Result<Version> {
    let text: Option<String> = row.get(2)?;
    let bytes: Option<Vec<u8>> = row.get(3)?;
    let labels: String = row.get(4)?;
    let details: String = row.get(6)?;
    Ok(Version {
        id: row.get(0)?,
        number: row.get(1)?,
        value: match text {
            Some(text) => Secret::Text(text),
            None => Secret::Bytes(bytes.unwrap_or_default()),
        },
        labels: serde_json::from_str(&labels).unwrap_or_default(),
        created: row.get(5)?,
        details: serde_json::from_str(&details).unwrap_or(Value::Null),
    })
}

/// Removes the entries whose time to go has passed.
fn sweep(store: &Store, space: &str, now: u64) -> Result<(), Problem> {
    let db = store.db();
    db.execute(
        "DELETE FROM secret_versions WHERE space = ?1 AND name IN
            (SELECT name FROM secret_entries WHERE space = ?1 AND goes_at <= ?2)",
        params![space, now],
    )?;
    db.execute(
        "DELETE FROM secret_entries WHERE space = ?1 AND goes_at <= ?2",
        params![space, now],
    )?;
    Ok(())
}

/// Adds an entry with no versions yet.
pub fn create(
    store: &Store,
    space: &str,
    name: &str,
    details: &Value,
    now: u64,
) -> Result<Entry, Problem> {
    sweep(store, space, now)?;
    let added = store.db().execute(
        "INSERT OR IGNORE INTO secret_entries (space, name, created, changed, goes_at, details)
         VALUES (?1, ?2, ?3, ?3, NULL, ?4)",
        params![space, name, now, details.to_string()],
    )?;
    if added == 0 {
        return Err(Problem::Exists(name.to_owned()));
    }
    get(store, space, name, now)
}

/// The entry, even one marked to go, or `None`.
pub fn find(store: &Store, space: &str, name: &str, now: u64) -> Result<Option<Entry>, Problem> {
    sweep(store, space, now)?;
    Ok(store
        .db()
        .query_row(
            "SELECT name, created, changed, goes_at, details FROM secret_entries
             WHERE space = ?1 AND name = ?2",
            params![space, name],
            entry,
        )
        .optional()?)
}

/// The entry, or [`Problem::NoEntry`].
pub fn get(store: &Store, space: &str, name: &str, now: u64) -> Result<Entry, Problem> {
    find(store, space, name, now)?.ok_or_else(|| Problem::NoEntry(name.to_owned()))
}

/// Every entry in the space, by name.
pub fn list(store: &Store, space: &str, now: u64) -> Result<Vec<Entry>, Problem> {
    sweep(store, space, now)?;
    let db = store.db();
    let mut query = db.prepare(
        "SELECT name, created, changed, goes_at, details FROM secret_entries
         WHERE space = ?1 ORDER BY name",
    )?;
    let entries = query
        .query_map([space], entry)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(entries)
}

/// Replaces what's kept about an entry, and marks it changed.
pub fn set_details(
    store: &Store,
    space: &str,
    name: &str,
    details: &Value,
    now: u64,
) -> Result<(), Problem> {
    let changed = store.db().execute(
        "UPDATE secret_entries SET details = ?3, changed = ?4 WHERE space = ?1 AND name = ?2",
        params![space, name, details.to_string(), now],
    )?;
    if changed == 0 {
        return Err(Problem::NoEntry(name.to_owned()));
    }
    Ok(())
}

/// Marks an entry to go at `at`, or keeps it again with `None`.
pub fn set_goes_at(
    store: &Store,
    space: &str,
    name: &str,
    at: Option<u64>,
    now: u64,
) -> Result<(), Problem> {
    let changed = store.db().execute(
        "UPDATE secret_entries SET goes_at = ?3, changed = ?4 WHERE space = ?1 AND name = ?2",
        params![space, name, at, now],
    )?;
    if changed == 0 {
        return Err(Problem::NoEntry(name.to_owned()));
    }
    Ok(())
}

/// Removes an entry and its versions at once.
pub fn remove(store: &Store, space: &str, name: &str) -> Result<(), Problem> {
    let db = store.db();
    db.execute(
        "DELETE FROM secret_versions WHERE space = ?1 AND name = ?2",
        params![space, name],
    )?;
    let removed = db.execute(
        "DELETE FROM secret_entries WHERE space = ?1 AND name = ?2",
        params![space, name],
    )?;
    if removed == 0 {
        return Err(Problem::NoEntry(name.to_owned()));
    }
    Ok(())
}

/// Adds a version with the next number, and moves `labels` onto it.
/// `id` of `None` uses the number as its ID.
pub fn add_version(
    store: &Store,
    space: &str,
    name: &str,
    new: NewVersion,
    now: u64,
) -> Result<Version, Problem> {
    get(store, space, name, now)?;
    let number: i64 = store.db().query_row(
        "SELECT COALESCE(MAX(number), 0) + 1 FROM secret_versions WHERE space = ?1 AND name = ?2",
        params![space, name],
        |row| row.get(0),
    )?;
    let id = new.id.unwrap_or_else(|| number.to_string());
    let (text, bytes) = match &new.value {
        Secret::Text(text) => (Some(text.as_str()), None),
        Secret::Bytes(bytes) => (None, Some(bytes.as_slice())),
    };
    store.db().execute(
        "INSERT INTO secret_versions (space, name, id, number, text, bytes, labels, created, details)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', ?7, ?8)",
        params![
            space,
            name,
            id,
            number,
            text,
            bytes,
            now,
            new.details.to_string()
        ],
    )?;
    store.db().execute(
        "UPDATE secret_entries SET changed = ?3 WHERE space = ?1 AND name = ?2",
        params![space, name, now],
    )?;
    relabel(store, space, name, &id, &new.labels, &[])?;
    version_by_id(store, space, name, &id)?.ok_or(Problem::NoVersion(id))
}

/// A version to add.
#[derive(Debug, Clone)]
pub struct NewVersion {
    pub id: Option<String>,
    pub value: Secret,
    pub labels: Vec<String>,
    pub details: Value,
}

/// Every version of an entry, newest first.
pub fn versions(store: &Store, space: &str, name: &str) -> Result<Vec<Version>, Problem> {
    let db = store.db();
    let mut query = db.prepare(
        "SELECT id, number, text, bytes, labels, created, details FROM secret_versions
         WHERE space = ?1 AND name = ?2 ORDER BY number DESC",
    )?;
    let versions = query
        .query_map(params![space, name], version)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(versions)
}

pub fn version_by_id(
    store: &Store,
    space: &str,
    name: &str,
    id: &str,
) -> Result<Option<Version>, Problem> {
    Ok(versions(store, space, name)?
        .into_iter()
        .find(|v| v.id == id))
}

/// The version carrying `label`, if any does.
pub fn version_by_label(
    store: &Store,
    space: &str,
    name: &str,
    label: &str,
) -> Result<Option<Version>, Problem> {
    Ok(versions(store, space, name)?
        .into_iter()
        .find(|v| v.labels.iter().any(|l| l == label)))
}

/// Puts `add` on version `id` (taking each off whichever version had it)
/// and takes `remove` off it. Gives, for each label added, the version
/// that had it before, if another did.
pub fn relabel(
    store: &Store,
    space: &str,
    name: &str,
    id: &str,
    add: &[String],
    remove: &[String],
) -> Result<Vec<(String, String)>, Problem> {
    let all = versions(store, space, name)?;
    if !all.iter().any(|v| v.id == id) {
        return Err(Problem::NoVersion(id.to_owned()));
    }
    let mut moved = Vec::new();
    let db = store.db();
    for v in &all {
        let mut labels = v.labels.clone();
        if v.id == id {
            labels.retain(|l| !remove.contains(l));
            for label in add {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            }
        } else {
            for label in add {
                if labels.contains(label) {
                    moved.push((label.clone(), v.id.clone()));
                }
            }
            labels.retain(|l| !add.contains(l));
        }
        if labels != v.labels {
            db.execute(
                "UPDATE secret_versions SET labels = ?4 WHERE space = ?1 AND name = ?2 AND id = ?3",
                params![
                    space,
                    name,
                    v.id,
                    serde_json::to_string(&labels).unwrap_or_default()
                ],
            )?;
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> Store {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        store
    }

    fn text(id: Option<&str>, value: &str, labels: &[&str]) -> NewVersion {
        NewVersion {
            id: id.map(str::to_owned),
            value: Secret::Text(value.to_owned()),
            labels: labels.iter().map(|l| l.to_string()).collect(),
            details: json!({}),
        }
    }

    #[test]
    fn keeps_entries_apart_by_space() {
        let store = store();
        create(&store, "a", "db", &json!({"note": 1}), 10).unwrap();
        assert_eq!(
            create(&store, "a", "db", &json!({}), 11),
            Err(Problem::Exists("db".into()))
        );
        create(&store, "b", "db", &json!({}), 12).unwrap();
        assert_eq!(get(&store, "a", "db", 13).unwrap().details["note"], 1);
        assert_eq!(list(&store, "a", 13).unwrap().len(), 1);
        assert_eq!(
            get(&store, "a", "nope", 13),
            Err(Problem::NoEntry("nope".into()))
        );
    }

    #[test]
    fn numbers_versions_and_moves_labels() {
        let store = store();
        create(&store, "s", "db", &json!({}), 1).unwrap();
        let first =
            add_version(&store, "s", "db", text(Some("v1"), "one", &["current"]), 2).unwrap();
        assert_eq!(
            (first.number, first.labels.clone()),
            (1, vec!["current".into()])
        );
        let second = add_version(&store, "s", "db", text(None, "two", &[]), 3).unwrap();
        assert_eq!(second.id, "2");
        let moved = relabel(&store, "s", "db", "2", &["current".into()], &[]).unwrap();
        assert_eq!(moved, vec![("current".to_string(), "v1".to_string())]);
        let current = version_by_label(&store, "s", "db", "current")
            .unwrap()
            .unwrap();
        assert_eq!(current.value, Secret::Text("two".into()));
        assert!(
            version_by_id(&store, "s", "db", "v1")
                .unwrap()
                .unwrap()
                .labels
                .is_empty()
        );
        relabel(&store, "s", "db", "2", &[], &["current".into()]).unwrap();
        assert!(
            version_by_label(&store, "s", "db", "current")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            relabel(&store, "s", "db", "9", &[], &[]),
            Err(Problem::NoVersion("9".into()))
        );
        assert_eq!(versions(&store, "s", "db").unwrap()[0].number, 2);
    }

    #[test]
    fn keeps_bytes_as_bytes() {
        let store = store();
        create(&store, "s", "key", &json!({}), 1).unwrap();
        let new = NewVersion {
            id: None,
            value: Secret::Bytes(vec![0, 255, 7]),
            labels: vec![],
            details: json!({}),
        };
        add_version(&store, "s", "key", new, 2).unwrap();
        assert_eq!(
            versions(&store, "s", "key").unwrap()[0].value,
            Secret::Bytes(vec![0, 255, 7])
        );
    }

    #[test]
    fn goes_when_its_time_comes_and_not_before() {
        let store = store();
        create(&store, "s", "old", &json!({}), 1).unwrap();
        add_version(&store, "s", "old", text(None, "x", &[]), 1).unwrap();
        set_goes_at(&store, "s", "old", Some(100), 2).unwrap();
        assert!(find(&store, "s", "old", 99).unwrap().unwrap().goes_at == Some(100));
        set_goes_at(&store, "s", "old", None, 50).unwrap();
        assert!(find(&store, "s", "old", 200).unwrap().is_some());
        set_goes_at(&store, "s", "old", Some(100), 60).unwrap();
        assert!(find(&store, "s", "old", 100).unwrap().is_none());
        assert!(versions(&store, "s", "old").unwrap().is_empty());
        // The name is free again.
        create(&store, "s", "old", &json!({}), 101).unwrap();
    }

    #[test]
    fn removes_at_once() {
        let store = store();
        create(&store, "s", "x", &json!({}), 1).unwrap();
        add_version(&store, "s", "x", text(None, "x", &[]), 1).unwrap();
        remove(&store, "s", "x").unwrap();
        assert!(find(&store, "s", "x", 2).unwrap().is_none());
        assert_eq!(remove(&store, "s", "x"), Err(Problem::NoEntry("x".into())));
    }
}
