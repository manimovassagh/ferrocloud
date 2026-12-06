//! Alarms, their history, and dashboards, in SQLite. An alarm's settings
//! are kept as the JSON `PutMetricAlarm` gives back; its state beside
//! them.

use rusqlite::{OptionalExtension, params};
use serde_json::{Map, Value};

use crate::store::Store;

#[derive(Debug, Clone, PartialEq)]
pub struct Alarm {
    pub name: String,
    /// Its settings, in the shape `DescribeAlarms` gives them.
    pub config: Map<String, Value>,
    pub state: String,
    pub reason: String,
    pub reason_data: Option<String>,
    /// Milliseconds since 1970.
    pub state_updated: u64,
    pub transitioned: u64,
    pub config_updated: u64,
    /// `SetAlarmState`'s state holds until then (milliseconds).
    pub held_until: u64,
    pub tags: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryItem {
    pub name: String,
    pub time: u64,
    pub kind: String,
    pub summary: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dashboard {
    pub name: String,
    pub body: String,
    pub modified: u64,
}

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS cloudwatch_alarms (
                 name TEXT PRIMARY KEY,
                 config TEXT NOT NULL,
                 state TEXT NOT NULL,
                 reason TEXT NOT NULL,
                 reason_data TEXT,
                 state_updated INTEGER NOT NULL,
                 transitioned INTEGER NOT NULL,
                 config_updated INTEGER NOT NULL,
                 held_until INTEGER NOT NULL,
                 tags TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS cloudwatch_alarm_history (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 time INTEGER NOT NULL,
                 kind TEXT NOT NULL,
                 summary TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS cloudwatch_dashboards (
                 name TEXT PRIMARY KEY,
                 body TEXT NOT NULL,
                 modified INTEGER NOT NULL
             );",
        )
        .map_err(|e| e.to_string())
}

fn object(text: &str) -> Map<String, Value> {
    serde_json::from_str(text).unwrap_or_default()
}

fn alarm_row(r: &rusqlite::Row) -> rusqlite::Result<Alarm> {
    Ok(Alarm {
        name: r.get(0)?,
        config: object(&r.get::<_, String>(1)?),
        state: r.get(2)?,
        reason: r.get(3)?,
        reason_data: r.get(4)?,
        state_updated: r.get::<_, i64>(5)? as u64,
        transitioned: r.get::<_, i64>(6)? as u64,
        config_updated: r.get::<_, i64>(7)? as u64,
        held_until: r.get::<_, i64>(8)? as u64,
        tags: object(&r.get::<_, String>(9)?),
    })
}

const ALARM_COLUMNS: &str = "name, config, state, reason, reason_data, state_updated, transitioned, config_updated, held_until, tags";

pub fn save_alarm(store: &Store, alarm: &Alarm) -> Result<(), String> {
    store
        .db()
        .execute(
            &format!("INSERT OR REPLACE INTO cloudwatch_alarms ({ALARM_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"),
            params![
                alarm.name,
                Value::Object(alarm.config.clone()).to_string(),
                alarm.state,
                alarm.reason,
                alarm.reason_data,
                alarm.state_updated as i64,
                alarm.transitioned as i64,
                alarm.config_updated as i64,
                alarm.held_until as i64,
                Value::Object(alarm.tags.clone()).to_string(),
            ],
        )
        .map(drop)
        .map_err(|e| e.to_string())
}

pub fn alarm(store: &Store, name: &str) -> Result<Option<Alarm>, String> {
    store
        .db()
        .query_row(
            &format!("SELECT {ALARM_COLUMNS} FROM cloudwatch_alarms WHERE name = ?1"),
            [name],
            alarm_row,
        )
        .optional()
        .map_err(|e| e.to_string())
}

/// Every alarm, by name.
pub fn alarms(store: &Store) -> Result<Vec<Alarm>, String> {
    let db = store.db();
    let mut query = db
        .prepare(&format!(
            "SELECT {ALARM_COLUMNS} FROM cloudwatch_alarms ORDER BY name"
        ))
        .map_err(|e| e.to_string())?;
    query
        .query_map([], alarm_row)
        .and_then(|rows| rows.collect())
        .map_err(|e| e.to_string())
}

pub fn delete_alarm(store: &Store, name: &str) -> Result<(), String> {
    let db = store.db();
    db.execute("DELETE FROM cloudwatch_alarms WHERE name = ?1", [name])
        .and_then(|_| {
            db.execute(
                "DELETE FROM cloudwatch_alarm_history WHERE name = ?1",
                [name],
            )
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

pub fn add_history(store: &Store, item: &HistoryItem) -> Result<(), String> {
    store
        .db()
        .execute(
            "INSERT INTO cloudwatch_alarm_history (name, time, kind, summary, data) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![item.name, item.time as i64, item.kind, item.summary, item.data],
        )
        .map(drop)
        .map_err(|e| e.to_string())
}

/// History, newest first, for one alarm or all.
pub fn history(store: &Store, name: Option<&str>) -> Result<Vec<HistoryItem>, String> {
    let db = store.db();
    let mut query = db
        .prepare(
            "SELECT name, time, kind, summary, data FROM cloudwatch_alarm_history
             WHERE ?1 IS NULL OR name = ?1 ORDER BY time DESC, id DESC",
        )
        .map_err(|e| e.to_string())?;
    query
        .query_map([name], |r| {
            Ok(HistoryItem {
                name: r.get(0)?,
                time: r.get::<_, i64>(1)? as u64,
                kind: r.get(2)?,
                summary: r.get(3)?,
                data: r.get(4)?,
            })
        })
        .and_then(|rows| rows.collect())
        .map_err(|e| e.to_string())
}

pub fn save_dashboard(store: &Store, dashboard: &Dashboard) -> Result<(), String> {
    store
        .db()
        .execute(
            "INSERT OR REPLACE INTO cloudwatch_dashboards (name, body, modified) VALUES (?1, ?2, ?3)",
            params![dashboard.name, dashboard.body, dashboard.modified as i64],
        )
        .map(drop)
        .map_err(|e| e.to_string())
}

fn dashboard_row(r: &rusqlite::Row) -> rusqlite::Result<Dashboard> {
    Ok(Dashboard {
        name: r.get(0)?,
        body: r.get(1)?,
        modified: r.get::<_, i64>(2)? as u64,
    })
}

pub fn dashboard(store: &Store, name: &str) -> Result<Option<Dashboard>, String> {
    store
        .db()
        .query_row(
            "SELECT name, body, modified FROM cloudwatch_dashboards WHERE name = ?1",
            [name],
            dashboard_row,
        )
        .optional()
        .map_err(|e| e.to_string())
}

pub fn dashboards(store: &Store) -> Result<Vec<Dashboard>, String> {
    let db = store.db();
    let mut query = db
        .prepare("SELECT name, body, modified FROM cloudwatch_dashboards ORDER BY name")
        .map_err(|e| e.to_string())?;
    query
        .query_map([], dashboard_row)
        .and_then(|rows| rows.collect())
        .map_err(|e| e.to_string())
}

pub fn delete_dashboard(store: &Store, name: &str) -> Result<(), String> {
    store
        .db()
        .execute("DELETE FROM cloudwatch_dashboards WHERE name = ?1", [name])
        .map(drop)
        .map_err(|e| e.to_string())
}
