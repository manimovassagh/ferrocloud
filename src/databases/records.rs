//! Database servers and their snapshots, in SQLite: each kept whole as
//! JSON, with its ID and status beside it. A change is read, made and
//! written while the database is held, so two never cross.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::Store;

/// What can go wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// One with that ID exists already.
    Exists(String),
    Internal(String),
}

impl From<rusqlite::Error> for Problem {
    fn from(e: rusqlite::Error) -> Self {
        Problem::Internal(e.to_string())
    }
}

impl From<serde_json::Error> for Problem {
    fn from(e: serde_json::Error) -> Self {
        Problem::Internal(e.to_string())
    }
}

/// A database server: what it runs, who may sign in, and how it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Database {
    pub id: String,
    /// `postgres`, `mysql` or `mariadb`.
    pub engine: String,
    /// The version it reports: `17.6`.
    pub version: String,
    /// The user that can do everything, and its password.
    pub user: String,
    pub password: String,
    /// MySQL's and MariaDB's own `root`, never shown: ferrocloud uses it
    /// to change the user's password.
    #[serde(default)]
    pub root_password: String,
    /// The database made at the start, if one was asked for.
    pub database: Option<String>,
    /// The port on the computer it was asked to be on.
    pub port: Option<u16>,
    /// The port on the computer it's on, once it has started.
    pub host_port: Option<u16>,
    /// `creating`, `available`, `stopped`… (see `mod.rs`).
    pub status: String,
    /// What's happening now, for people: "Downloading the image (40%)".
    #[serde(default)]
    pub note: String,
    pub created: u64,
    /// The snapshot it starts from, instead of empty.
    pub from_snapshot: Option<String>,
    /// What its container's label names it: an ARN.
    pub resource: String,
    /// Changes still to make: `password`, `recreate`, `final_snapshot`.
    #[serde(default)]
    pub pending: Value,
    /// Whatever the way in keeps about it.
    #[serde(default)]
    pub details: Value,
    /// Its last measured use: `cpu`, `memory`, `connections`, `disk`…
    #[serde(default)]
    pub stats: Value,
}

/// A copy of a database server's data, kept to start new ones from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub id: String,
    /// The database it was taken of.
    pub database: String,
    pub engine: String,
    pub version: String,
    pub user: String,
    pub password: String,
    #[serde(default)]
    pub root_password: String,
    pub database_name: Option<String>,
    pub port: Option<u16>,
    /// `creating`, `available`, `deleting` or `failed`.
    pub status: String,
    /// How far the copy is, 0 to 100.
    #[serde(default)]
    pub progress: u8,
    pub created: u64,
    pub resource: String,
    #[serde(default)]
    pub details: Value,
}

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS database_servers (
                id      TEXT PRIMARY KEY,
                status  TEXT NOT NULL,
                body    TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS database_snapshots (
                id      TEXT PRIMARY KEY,
                status  TEXT NOT NULL,
                body    TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())
}

/// The two kinds kept, each in its own table.
trait Kept: Serialize + for<'de> Deserialize<'de> {
    const TABLE: &'static str;
    fn id(&self) -> &str;
    fn status(&self) -> &str;
}

impl Kept for Database {
    const TABLE: &'static str = "database_servers";
    fn id(&self) -> &str {
        &self.id
    }
    fn status(&self) -> &str {
        &self.status
    }
}

impl Kept for Snapshot {
    const TABLE: &'static str = "database_snapshots";
    fn id(&self) -> &str {
        &self.id
    }
    fn status(&self) -> &str {
        &self.status
    }
}

fn insert<T: Kept>(store: &Store, value: &T) -> Result<(), Problem> {
    let db = store.db();
    let added = db.execute(
        &format!(
            "INSERT OR IGNORE INTO {} (id, status, body) VALUES (?1, ?2, ?3)",
            T::TABLE
        ),
        params![value.id(), value.status(), serde_json::to_string(value)?],
    )?;
    if added == 0 {
        return Err(Problem::Exists(value.id().to_owned()));
    }
    Ok(())
}

fn get<T: Kept>(store: &Store, id: &str) -> Result<Option<T>, Problem> {
    let body: Option<String> = store
        .db()
        .query_row(
            &format!("SELECT body FROM {} WHERE id = ?1", T::TABLE),
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(body.map(|b| serde_json::from_str(&b)).transpose()?)
}

fn all<T: Kept>(store: &Store) -> Result<Vec<T>, Problem> {
    let db = store.db();
    let mut query = db.prepare(&format!("SELECT body FROM {} ORDER BY id", T::TABLE))?;
    let bodies: Vec<String> = query
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(bodies
        .iter()
        .filter_map(|b| serde_json::from_str(b).ok())
        .collect())
}

/// Reads one, lets `change` change it (saying whether to keep the change),
/// and writes it back: all while the database is held. Gives back how it
/// is now, or None when there's none.
fn change<T: Kept>(
    store: &Store,
    id: &str,
    change: impl FnOnce(&mut T) -> bool,
) -> Result<Option<T>, Problem> {
    let db = store.db();
    let body: Option<String> = db
        .query_row(
            &format!("SELECT body FROM {} WHERE id = ?1", T::TABLE),
            [id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(body) = body else {
        return Ok(None);
    };
    let mut value: T = serde_json::from_str(&body)?;
    if change(&mut value) {
        db.execute(
            &format!(
                "UPDATE {} SET status = ?2, body = ?3 WHERE id = ?1",
                T::TABLE
            ),
            params![id, value.status(), serde_json::to_string(&value)?],
        )?;
    }
    Ok(Some(value))
}

fn remove<T: Kept>(store: &Store, id: &str) -> Result<bool, Problem> {
    Ok(store
        .db()
        .execute(&format!("DELETE FROM {} WHERE id = ?1", T::TABLE), [id])?
        > 0)
}

pub fn insert_database(store: &Store, database: &Database) -> Result<(), Problem> {
    insert(store, database)
}

pub fn database(store: &Store, id: &str) -> Result<Option<Database>, Problem> {
    get(store, id)
}

pub fn databases(store: &Store) -> Result<Vec<Database>, Problem> {
    all(store)
}

pub fn change_database(
    store: &Store,
    id: &str,
    f: impl FnOnce(&mut Database) -> bool,
) -> Result<Option<Database>, Problem> {
    change(store, id, f)
}

/// Moves it from one of `from` to `to`, with a note; false when it was in
/// none of them (someone changed it meanwhile) or is gone.
pub fn move_database(
    store: &Store,
    id: &str,
    from: &[&str],
    to: &str,
    note: &str,
) -> Result<bool, Problem> {
    let mut moved = false;
    change_database(store, id, |db| {
        moved = from.contains(&db.status.as_str());
        if moved {
            db.status = to.to_owned();
            db.note = note.to_owned();
        }
        moved
    })?;
    Ok(moved)
}

pub fn remove_database(store: &Store, id: &str) -> Result<bool, Problem> {
    remove::<Database>(store, id)
}

pub fn insert_snapshot(store: &Store, snapshot: &Snapshot) -> Result<(), Problem> {
    insert(store, snapshot)
}

pub fn snapshot(store: &Store, id: &str) -> Result<Option<Snapshot>, Problem> {
    get(store, id)
}

pub fn snapshots(store: &Store) -> Result<Vec<Snapshot>, Problem> {
    all(store)
}

pub fn change_snapshot(
    store: &Store,
    id: &str,
    f: impl FnOnce(&mut Snapshot) -> bool,
) -> Result<Option<Snapshot>, Problem> {
    change(store, id, f)
}

pub fn remove_snapshot(store: &Store, id: &str) -> Result<bool, Problem> {
    remove::<Snapshot>(store, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        store
    }

    #[test]
    fn keeps_databases_and_moves_them_only_from_where_they_are() {
        let store = store();
        let db = Database {
            id: "app".into(),
            engine: "postgres".into(),
            status: "creating".into(),
            ..Default::default()
        };
        insert_database(&store, &db).unwrap();
        assert_eq!(
            insert_database(&store, &db),
            Err(Problem::Exists("app".into()))
        );
        assert!(move_database(&store, "app", &["creating"], "available", "").unwrap());
        assert!(!move_database(&store, "app", &["creating"], "failed", "").unwrap());
        assert!(!move_database(&store, "gone", &["creating"], "failed", "").unwrap());
        let now = database(&store, "app").unwrap().unwrap();
        assert_eq!(now.status, "available");
        let changed = change_database(&store, "app", |d| {
            d.host_port = Some(54321);
            true
        })
        .unwrap()
        .unwrap();
        assert_eq!(changed.host_port, Some(54321));
        assert_eq!(databases(&store).unwrap().len(), 1);
        assert!(remove_database(&store, "app").unwrap());
        assert!(database(&store, "app").unwrap().is_none());
    }

    #[test]
    fn keeps_snapshots() {
        let store = store();
        let snap = Snapshot {
            id: "before".into(),
            database: "app".into(),
            status: "creating".into(),
            ..Default::default()
        };
        insert_snapshot(&store, &snap).unwrap();
        change_snapshot(&store, "before", |s| {
            s.status = "available".into();
            s.progress = 100;
            true
        })
        .unwrap();
        assert_eq!(snapshots(&store).unwrap()[0].progress, 100);
        assert!(remove_snapshot(&store, "before").unwrap());
        assert!(snapshot(&store, "before").unwrap().is_none());
    }
}
