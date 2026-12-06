//! Series and their points in SQLite. A series is a namespace, a name
//! and its dimensions; a point is what arrived for it in one second:
//! how many values, their sum, the smallest and the largest. Points
//! older than the retention are dropped as new ones arrive.

use rusqlite::{Connection, OptionalExtension, params};

use crate::store::Store;

/// How long points are kept, in seconds: fifteen days.
pub const RETENTION: u64 = 15 * 24 * 3600;

/// One value, or a summary of several, for one series at one time.
#[derive(Debug, Clone, PartialEq)]
pub struct Datum {
    pub namespace: String,
    pub name: String,
    pub dimensions: Vec<(String, String)>,
    pub unit: Option<String>,
    /// Seconds since 1970.
    pub at: u64,
    pub count: f64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
}

impl Datum {
    /// One value.
    pub fn value(
        namespace: &str,
        name: &str,
        dimensions: &[(&str, &str)],
        unit: &str,
        at: u64,
        value: f64,
    ) -> Datum {
        Datum {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            dimensions: dimensions
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            unit: Some(unit.to_owned()),
            at,
            count: 1.0,
            sum: value,
            min: value,
            max: value,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub id: i64,
    pub namespace: String,
    pub name: String,
    pub dimensions: Vec<(String, String)>,
    pub unit: Option<String>,
    /// When it last had a point, in seconds since 1970.
    pub last: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: u64,
    pub count: f64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
}

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS metric_series (
                 id INTEGER PRIMARY KEY,
                 namespace TEXT NOT NULL,
                 name TEXT NOT NULL,
                 dimensions TEXT NOT NULL,
                 unit TEXT,
                 last INTEGER NOT NULL,
                 UNIQUE (namespace, name, dimensions)
             );
             CREATE TABLE IF NOT EXISTS metric_points (
                 series INTEGER NOT NULL,
                 at INTEGER NOT NULL,
                 count REAL NOT NULL,
                 sum REAL NOT NULL,
                 min REAL NOT NULL,
                 max REAL NOT NULL,
                 PRIMARY KEY (series, at)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS metric_points_age ON metric_points (at);",
        )
        .map_err(|e| e.to_string())
}

/// Dimensions as one text, in name order, so equal sets are equal.
fn dimensions_text(dimensions: &[(String, String)]) -> String {
    let mut sorted = dimensions.to_vec();
    sorted.sort();
    serde_json::to_string(&sorted).unwrap_or_default()
}

fn dimensions_from(text: &str) -> Vec<(String, String)> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Adds data, all in one transaction.
pub fn record(store: &Store, data: &[Datum]) -> Result<(), String> {
    if data.is_empty() {
        return Ok(());
    }
    let mut db = store.db();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    for datum in data {
        add(&tx, datum).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

fn add(db: &Connection, datum: &Datum) -> rusqlite::Result<()> {
    let dimensions = dimensions_text(&datum.dimensions);
    db.prepare_cached(
        "INSERT INTO metric_series (namespace, name, dimensions, unit, last) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (namespace, name, dimensions) DO UPDATE SET
             last = MAX(last, excluded.last), unit = COALESCE(excluded.unit, unit)",
    )?
    .execute(params![datum.namespace, datum.name, dimensions, datum.unit, datum.at as i64])?;
    let id: i64 = db
        .prepare_cached(
            "SELECT id FROM metric_series WHERE namespace = ?1 AND name = ?2 AND dimensions = ?3",
        )?
        .query_row(params![datum.namespace, datum.name, dimensions], |r| {
            r.get(0)
        })?;
    db.prepare_cached(
        "INSERT INTO metric_points (series, at, count, sum, min, max) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (series, at) DO UPDATE SET
             count = count + excluded.count, sum = sum + excluded.sum,
             min = MIN(min, excluded.min), max = MAX(max, excluded.max)",
    )?
    .execute(params![id, datum.at as i64, datum.count, datum.sum, datum.min, datum.max])?;
    Ok(())
}

/// Drops points older than the retention, and series left without any.
pub fn forget(store: &Store, now: u64) -> Result<(), String> {
    let before = now.saturating_sub(RETENTION) as i64;
    let db = store.db();
    db.execute("DELETE FROM metric_points WHERE at < ?1", [before])
        .and_then(|_| db.execute("DELETE FROM metric_series WHERE last < ?1", [before]))
        .map(drop)
        .map_err(|e| e.to_string())
}

fn series_row(r: &rusqlite::Row) -> rusqlite::Result<Series> {
    Ok(Series {
        id: r.get(0)?,
        namespace: r.get(1)?,
        name: r.get(2)?,
        dimensions: dimensions_from(&r.get::<_, String>(3)?),
        unit: r.get(4)?,
        last: r.get::<_, i64>(5)? as u64,
    })
}

/// Series that match: a namespace and name if given, and having each of
/// the dimensions (with that value, if one is given). Newest first.
pub fn series(
    store: &Store,
    namespace: Option<&str>,
    name: Option<&str>,
    having: &[(String, Option<String>)],
    since: Option<u64>,
) -> Result<Vec<Series>, String> {
    let db = store.db();
    let mut query = db
        .prepare_cached(
            "SELECT id, namespace, name, dimensions, unit, last FROM metric_series
             WHERE (?1 IS NULL OR namespace = ?1) AND (?2 IS NULL OR name = ?2) AND last >= ?3
             ORDER BY namespace, name, dimensions",
        )
        .map_err(|e| e.to_string())?;
    let all: Vec<Series> = query
        .query_map(
            params![namespace, name, since.unwrap_or(0) as i64],
            series_row,
        )
        .and_then(|rows| rows.collect())
        .map_err(|e| e.to_string())?;
    Ok(all
        .into_iter()
        .filter(|s| {
            having.iter().all(|(key, value)| {
                s.dimensions
                    .iter()
                    .any(|(k, v)| k == key && value.as_ref().is_none_or(|want| want == v))
            })
        })
        .collect())
}

/// The series with exactly these dimensions.
pub fn find(
    store: &Store,
    namespace: &str,
    name: &str,
    dimensions: &[(String, String)],
) -> Result<Option<Series>, String> {
    store
        .db()
        .query_row(
            "SELECT id, namespace, name, dimensions, unit, last FROM metric_series
             WHERE namespace = ?1 AND name = ?2 AND dimensions = ?3",
            params![namespace, name, dimensions_text(dimensions)],
            series_row,
        )
        .optional()
        .map_err(|e| e.to_string())
}

/// A series' points from `from` up to (not including) `to`, in seconds.
pub fn points(store: &Store, series: i64, from: u64, to: u64) -> Result<Vec<Point>, String> {
    let db = store.db();
    let mut query = db
        .prepare_cached(
            "SELECT at, count, sum, min, max FROM metric_points
             WHERE series = ?1 AND at >= ?2 AND at < ?3 ORDER BY at",
        )
        .map_err(|e| e.to_string())?;
    query
        .query_map(params![series, from as i64, to as i64], |r| {
            Ok(Point {
                at: r.get::<_, i64>(0)? as u64,
                count: r.get(1)?,
                sum: r.get(2)?,
                min: r.get(3)?,
                max: r.get(4)?,
            })
        })
        .and_then(|rows| rows.collect())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_points_in_the_same_second() {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        let d = |at, v| {
            Datum::value(
                "App",
                "Latency",
                &[("Service", "s3")],
                "Milliseconds",
                at,
                v,
            )
        };
        record(&store, &[d(100, 5.0), d(100, 15.0), d(101, 1.0)]).unwrap();
        let s = find(&store, "App", "Latency", &[("Service".into(), "s3".into())])
            .unwrap()
            .unwrap();
        assert_eq!(s.last, 101);
        let p = points(&store, s.id, 0, 200).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].count, p[0].sum, p[0].min, p[0].max),
            (2.0, 20.0, 5.0, 15.0)
        );
        let having = series(&store, Some("App"), None, &[("Service".into(), None)], None).unwrap();
        assert_eq!(having.len(), 1);
        let other = series(
            &store,
            None,
            None,
            &[("Service".into(), Some("sqs".into()))],
            None,
        )
        .unwrap();
        assert!(other.is_empty());
        forget(&store, 101 + RETENTION).unwrap();
        assert_eq!(points(&store, s.id, 0, 200).unwrap().len(), 1);
    }
}
