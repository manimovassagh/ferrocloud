//! Groups, streams, lines, metric filters and queries in SQLite, and the
//! rules on them.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

use super::pattern::Pattern;
use super::query::{self, Query};
use crate::metrics::Datum;
use crate::store::Store;

/// What can go wrong, in the core's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NoGroup(String),
    NoStream(String),
    NoFilter(String),
    NoQuery(String),
    Exists(String),
    Invalid(String),
    Internal(String),
}

impl From<rusqlite::Error> for Problem {
    fn from(e: rusqlite::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS log_groups (
                region TEXT NOT NULL,
                name TEXT NOT NULL,
                created INTEGER NOT NULL,
                retention INTEGER,
                class TEXT NOT NULL,
                kms TEXT,
                tags TEXT NOT NULL,
                PRIMARY KEY (region, name)
            );
            CREATE TABLE IF NOT EXISTS log_streams (
                region TEXT NOT NULL,
                grp TEXT NOT NULL,
                name TEXT NOT NULL,
                created INTEGER NOT NULL,
                first_event INTEGER,
                last_event INTEGER,
                last_ingestion INTEGER,
                bytes INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (region, grp, name)
            );
            CREATE TABLE IF NOT EXISTS log_events (
                id INTEGER PRIMARY KEY,
                region TEXT NOT NULL,
                grp TEXT NOT NULL,
                stream TEXT NOT NULL,
                at INTEGER NOT NULL,
                ingested INTEGER NOT NULL,
                message TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS log_events_by_time ON log_events (region, grp, at, id);
            CREATE INDEX IF NOT EXISTS log_events_by_stream ON log_events (region, grp, stream, id);
            CREATE TABLE IF NOT EXISTS log_metric_filters (
                region TEXT NOT NULL,
                grp TEXT NOT NULL,
                name TEXT NOT NULL,
                pattern TEXT NOT NULL,
                metrics TEXT NOT NULL,
                created INTEGER NOT NULL,
                PRIMARY KEY (region, grp, name)
            );
            CREATE TABLE IF NOT EXISTS log_queries (
                id TEXT PRIMARY KEY,
                region TEXT NOT NULL,
                groups TEXT NOT NULL,
                query TEXT NOT NULL,
                created INTEGER NOT NULL,
                status TEXT NOT NULL,
                results TEXT NOT NULL,
                matched INTEGER NOT NULL,
                scanned INTEGER NOT NULL,
                bytes INTEGER NOT NULL
            );",
        )
        .map_err(|e| e.to_string())
}

/// A group of streams.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    /// Milliseconds since 1970.
    pub created: u64,
    /// Days lines are kept; forever when none.
    pub retention: Option<u32>,
    /// `STANDARD` or `INFREQUENT_ACCESS`: kept.
    pub class: String,
    pub kms: Option<String>,
    pub tags: Map<String, Value>,
    pub bytes: u64,
    pub filters: u32,
}

/// One stream of lines in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    pub name: String,
    pub created: u64,
    pub first_event: Option<u64>,
    pub last_event: Option<u64>,
    pub last_ingestion: Option<u64>,
    pub bytes: u64,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: i64,
    pub stream: String,
    /// When it happened, and when it came in: ms since 1970.
    pub at: u64,
    pub ingested: u64,
    pub message: String,
}

/// The days a group may keep its lines, as AWS allows them.
pub const RETENTIONS: &[u32] = &[
    1, 3, 5, 7, 14, 30, 60, 90, 120, 150, 180, 365, 400, 545, 731, 1096, 1827, 2192, 2557, 2922,
    3288, 3653,
];

fn group_from(row: &rusqlite::Row) -> rusqlite::Result<Group> {
    let tags: String = row.get(5)?;
    Ok(Group {
        name: row.get(0)?,
        created: row.get(1)?,
        retention: row.get(2)?,
        class: row.get(3)?,
        kms: row.get(4)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        bytes: row.get::<_, Option<u64>>(6)?.unwrap_or(0),
        filters: row.get(7)?,
    })
}

const GROUP_COLUMNS: &str = "g.name, g.created, g.retention, g.class, g.kms, g.tags,
    (SELECT SUM(bytes) FROM log_streams s WHERE s.region = g.region AND s.grp = g.name),
    (SELECT COUNT(*) FROM log_metric_filters f WHERE f.region = g.region AND f.grp = g.name)";

pub fn create_group(
    db: &Connection,
    region: &str,
    name: &str,
    now: u64,
    class: &str,
    kms: Option<&str>,
    tags: &Map<String, Value>,
) -> Result<(), Problem> {
    check_name(name, "log group")?;
    let made = db.execute(
        "INSERT OR IGNORE INTO log_groups (region, name, created, class, kms, tags)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            region,
            name,
            now,
            class,
            kms,
            Value::Object(tags.clone()).to_string()
        ],
    )?;
    if made == 0 {
        return Err(Problem::Exists(name.to_owned()));
    }
    Ok(())
}

fn check_name(name: &str, what: &str) -> Result<(), Problem> {
    let sized = (1..=512).contains(&name.len());
    if what == "log stream" {
        // Anything but ':' and '*', as Lambda's `2026/12/13/[$LATEST]…`.
        return if sized && !name.contains([':', '*']) {
            Ok(())
        } else {
            Err(Problem::Invalid(format!(
                "the {what} name '{name}' must be 1 to 512 characters, without ':' or '*'"
            )))
        };
    }
    let ok = sized
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-/.#".contains(c));
    if ok {
        Ok(())
    } else {
        Err(Problem::Invalid(format!(
            "the {what} name '{name}' must be 1 to 512 of a-z, A-Z, 0-9, '_', '-', '/', '.' and '#'"
        )))
    }
}

pub fn group(db: &Connection, region: &str, name: &str) -> Result<Group, Problem> {
    db.query_row(
        &format!("SELECT {GROUP_COLUMNS} FROM log_groups g WHERE g.region = ?1 AND g.name = ?2"),
        params![region, name],
        group_from,
    )
    .optional()?
    .ok_or_else(|| Problem::NoGroup(name.to_owned()))
}

/// Groups in name order, those whose name starts with `prefix` or holds
/// `pattern`.
pub fn groups(
    db: &Connection,
    region: &str,
    prefix: &str,
    pattern: Option<&str>,
) -> Result<Vec<Group>, Problem> {
    let mut statement = db.prepare(&format!(
        "SELECT {GROUP_COLUMNS} FROM log_groups g WHERE g.region = ?1 ORDER BY g.name"
    ))?;
    let all = statement
        .query_map(params![region], group_from)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(all
        .into_iter()
        .filter(|g| g.name.starts_with(prefix))
        .filter(|g| pattern.is_none_or(|p| g.name.to_lowercase().contains(&p.to_lowercase())))
        .collect())
}

/// The regions that have groups.
pub fn regions(db: &Connection) -> Result<Vec<String>, Problem> {
    let mut statement = db.prepare("SELECT DISTINCT region FROM log_groups ORDER BY region")?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The newest `limit` lines across a group's streams, newest first.
pub fn latest(
    db: &Connection,
    region: &str,
    grp: &str,
    limit: usize,
) -> Result<Vec<Event>, Problem> {
    group(db, region, grp)?;
    let mut statement = db.prepare(
        "SELECT id, stream, at, ingested, message FROM log_events
         WHERE region = ?1 AND grp = ?2 ORDER BY at DESC, id DESC LIMIT ?3",
    )?;
    Ok(statement
        .query_map(params![region, grp, limit as i64], event_from)?
        .collect::<Result<Vec<_>, _>>()?)
}

pub fn delete_group(db: &Connection, region: &str, name: &str) -> Result<(), Problem> {
    group(db, region, name)?;
    for table in ["log_events", "log_streams", "log_metric_filters"] {
        db.execute(
            &format!("DELETE FROM {table} WHERE region = ?1 AND grp = ?2"),
            params![region, name],
        )?;
    }
    db.execute(
        "DELETE FROM log_groups WHERE region = ?1 AND name = ?2",
        params![region, name],
    )?;
    Ok(())
}

pub fn set_retention(
    db: &Connection,
    region: &str,
    name: &str,
    days: Option<u32>,
) -> Result<(), Problem> {
    if let Some(days) = days
        && !RETENTIONS.contains(&days)
    {
        return Err(Problem::Invalid(format!(
            "retentionInDays {days} isn't one of {RETENTIONS:?}"
        )));
    }
    group(db, region, name)?;
    db.execute(
        "UPDATE log_groups SET retention = ?3 WHERE region = ?1 AND name = ?2",
        params![region, name, days],
    )?;
    Ok(())
}

pub fn set_kms(
    db: &Connection,
    region: &str,
    name: &str,
    kms: Option<&str>,
) -> Result<(), Problem> {
    group(db, region, name)?;
    db.execute(
        "UPDATE log_groups SET kms = ?3 WHERE region = ?1 AND name = ?2",
        params![region, name, kms],
    )?;
    Ok(())
}

pub fn set_tags(
    db: &Connection,
    region: &str,
    name: &str,
    tags: &Map<String, Value>,
) -> Result<(), Problem> {
    group(db, region, name)?;
    db.execute(
        "UPDATE log_groups SET tags = ?3 WHERE region = ?1 AND name = ?2",
        params![region, name, Value::Object(tags.clone()).to_string()],
    )?;
    Ok(())
}

pub fn create_stream(
    db: &Connection,
    region: &str,
    grp: &str,
    name: &str,
    now: u64,
) -> Result<(), Problem> {
    check_name(name, "log stream")?;
    group(db, region, grp)?;
    let made = db.execute(
        "INSERT OR IGNORE INTO log_streams (region, grp, name, created) VALUES (?1, ?2, ?3, ?4)",
        params![region, grp, name, now],
    )?;
    if made == 0 {
        return Err(Problem::Exists(name.to_owned()));
    }
    Ok(())
}

fn stream_from(row: &rusqlite::Row) -> rusqlite::Result<Stream> {
    Ok(Stream {
        name: row.get(0)?,
        created: row.get(1)?,
        first_event: row.get(2)?,
        last_event: row.get(3)?,
        last_ingestion: row.get(4)?,
        bytes: row.get(5)?,
    })
}

pub fn stream(db: &Connection, region: &str, grp: &str, name: &str) -> Result<Stream, Problem> {
    db.query_row(
        "SELECT name, created, first_event, last_event, last_ingestion, bytes
         FROM log_streams WHERE region = ?1 AND grp = ?2 AND name = ?3",
        params![region, grp, name],
        stream_from,
    )
    .optional()?
    .ok_or_else(|| Problem::NoStream(name.to_owned()))
}

/// A group's streams whose names start with `prefix`, in name order.
pub fn streams(
    db: &Connection,
    region: &str,
    grp: &str,
    prefix: &str,
) -> Result<Vec<Stream>, Problem> {
    group(db, region, grp)?;
    let mut statement = db.prepare(
        "SELECT name, created, first_event, last_event, last_ingestion, bytes
         FROM log_streams WHERE region = ?1 AND grp = ?2 ORDER BY name",
    )?;
    let all = statement
        .query_map(params![region, grp], stream_from)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(all
        .into_iter()
        .filter(|s| s.name.starts_with(prefix))
        .collect())
}

pub fn delete_stream(db: &Connection, region: &str, grp: &str, name: &str) -> Result<(), Problem> {
    group(db, region, grp)?;
    stream(db, region, grp, name)?;
    db.execute(
        "DELETE FROM log_events WHERE region = ?1 AND grp = ?2 AND stream = ?3",
        params![region, grp, name],
    )?;
    db.execute(
        "DELETE FROM log_streams WHERE region = ?1 AND grp = ?2 AND name = ?3",
        params![region, grp, name],
    )?;
    Ok(())
}

/// Why lines weren't kept: too old, too new, or past the group's keeping.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rejected {
    /// Lines before this index were too new.
    pub too_new_from: Option<usize>,
    /// Lines up to this index were too old.
    pub too_old_until: Option<usize>,
    pub expired_until: Option<usize>,
}

/// How far ahead and behind a line's time may be, as AWS has it.
const AHEAD_MS: u64 = 2 * 3_600_000;
const BEHIND_MS: u64 = 14 * 86_400_000;

/// Adds lines (time, text) to a stream, in the order of their times.
/// Gives back the CloudWatch numbers the group's metric filters make.
pub fn put(
    db: &Connection,
    region: &str,
    grp: &str,
    name: &str,
    lines: &[(u64, String)],
    now: u64,
) -> Result<(Rejected, Vec<Datum>), Problem> {
    let group = group(db, region, grp)?;
    stream(db, region, grp, name)?;
    if lines.windows(2).any(|w| w[0].0 > w[1].0) {
        return Err(Problem::Invalid(
            "Log events in a single PutLogEvents request must be in chronological order.".into(),
        ));
    }
    let mut rejected = Rejected::default();
    let kept_from = group
        .retention
        .map(|days| now.saturating_sub(u64::from(days) * 86_400_000));
    let filters = metric_filters(db, region, grp)?;
    let mut data = Vec::new();
    let mut bytes = 0u64;
    let (mut first, mut last) = (None::<u64>, None::<u64>);
    for (i, (at, message)) in lines.iter().enumerate() {
        if *at > now + AHEAD_MS {
            rejected.too_new_from.get_or_insert(i);
            continue;
        }
        if *at + BEHIND_MS < now {
            rejected.too_old_until = Some(i + 1);
            continue;
        }
        if kept_from.is_some_and(|from| *at < from) {
            rejected.expired_until = Some(i + 1);
            continue;
        }
        db.execute(
            "INSERT INTO log_events (region, grp, stream, at, ingested, message)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![region, grp, name, at, now, message],
        )?;
        bytes += message.len() as u64 + 26;
        first = Some(first.map_or(*at, |f| f.min(*at)));
        last = Some(last.map_or(*at, |l| l.max(*at)));
        for filter in &filters {
            data.extend(filter.datum(message, *at));
        }
    }
    if let (Some(first), Some(last)) = (first, last) {
        db.execute(
            "UPDATE log_streams SET
                first_event = MIN(COALESCE(first_event, ?4), ?4),
                last_event = MAX(COALESCE(last_event, ?5), ?5),
                last_ingestion = ?6,
                bytes = bytes + ?7
             WHERE region = ?1 AND grp = ?2 AND name = ?3",
            params![region, grp, name, first, last, now, bytes],
        )?;
    }
    Ok((rejected, data))
}

/// Adds lines as a service does for what it runs (Lambda): the group
/// and the stream are made when they're not there. Metric filters' numbers
/// are written too.
pub fn append(
    store: &Store,
    region: &str,
    grp: &str,
    name: &str,
    lines: &[(u64, String)],
) -> Result<(), Problem> {
    let now = crate::clock::now_millis();
    let data = {
        let db = store.db();
        let made = create_group(&db, region, grp, now, "STANDARD", None, &Map::new());
        if !matches!(made, Ok(()) | Err(Problem::Exists(_))) {
            return made;
        }
        match create_stream(&db, region, grp, name, now) {
            Ok(()) | Err(Problem::Exists(_)) => {}
            Err(e) => return Err(e),
        }
        let mut lines = lines.to_vec();
        lines.sort_by_key(|(at, _)| *at);
        put(&db, region, grp, name, &lines, now)?.1
    };
    let _ = crate::metrics::records::record(store, &data);
    Ok(())
}

fn event_from(row: &rusqlite::Row) -> rusqlite::Result<Event> {
    Ok(Event {
        id: row.get(0)?,
        stream: row.get(1)?,
        at: row.get(2)?,
        ingested: row.get(3)?,
        message: row.get(4)?,
    })
}

/// Where reading a stream goes on from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The oldest lines first.
    Head,
    /// The newest lines.
    Tail,
    /// Lines after this one.
    After(i64),
    /// Lines before this one.
    Before(i64),
}

/// Up to `limit` of a stream's lines between two times (ms, the end not
/// included), oldest first.
pub fn read(
    db: &Connection,
    region: &str,
    grp: &str,
    name: &str,
    span: (Option<u64>, Option<u64>),
    from: Place,
    limit: usize,
) -> Result<Vec<Event>, Problem> {
    group(db, region, grp)?;
    stream(db, region, grp, name)?;
    let (start, end) = (
        span.0.unwrap_or(0) as i64,
        span.1.map_or(i64::MAX, |e| e as i64),
    );
    let (condition, newest_first) = match from {
        Place::Head => ("1", false),
        Place::Tail => ("1", true),
        Place::After(_) => ("id > ?6", false),
        Place::Before(_) => ("id < ?6", true),
    };
    let mark = match from {
        Place::After(id) | Place::Before(id) => id,
        _ => 0,
    };
    let sql = format!(
        "SELECT id, stream, at, ingested, message FROM log_events
         WHERE region = ?1 AND grp = ?2 AND stream = ?3 AND at >= ?4 AND at < ?5 AND {condition}
         ORDER BY at {order}, id {order} LIMIT ?7",
        order = if newest_first { "DESC" } else { "ASC" }
    );
    let mut statement = db.prepare(&sql)?;
    let mut events = statement
        .query_map(
            params![region, grp, name, start, end, mark, limit as i64],
            event_from,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    if newest_first {
        events.reverse();
    }
    Ok(events)
}

/// What a search looks through.
#[derive(Debug, Clone, Default)]
pub struct Search<'a> {
    /// Only these streams, when given.
    pub streams: Option<&'a [String]>,
    pub stream_prefix: Option<&'a str>,
    pub start: Option<u64>,
    pub end: Option<u64>,
    /// Go on after this line: its time and ID.
    pub after: Option<(u64, i64)>,
    pub limit: usize,
}

/// Lines across a group's streams that match `pattern`, in time order.
/// Gives back whether there may be more.
pub fn search(
    db: &Connection,
    region: &str,
    grp: &str,
    pattern: &Pattern,
    search: &Search,
) -> Result<(Vec<Event>, bool), Problem> {
    group(db, region, grp)?;
    let (after_at, after_id) = search.after.map_or((-1, -1), |(at, id)| (at as i64, id));
    let start = search.start.unwrap_or(0) as i64;
    let end = search.end.map_or(i64::MAX, |e| e as i64);
    let mut statement = db.prepare(
        "SELECT id, stream, at, ingested, message FROM log_events
         WHERE region = ?1 AND grp = ?2 AND at >= ?3 AND at <= ?4
           AND (at > ?5 OR (at = ?5 AND id > ?6))
         ORDER BY at, id LIMIT ?7",
    )?;
    let mut found = Vec::new();
    let (mut from_at, mut from_id) = (after_at, after_id);
    // Read in pieces so a search through many lines doesn't hold them all.
    loop {
        let piece = statement
            .query_map(
                params![region, grp, start, end, from_at, from_id, 2000],
                event_from,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let done = piece.len() < 2000;
        for event in piece {
            from_at = event.at as i64;
            from_id = event.id;
            let wanted_stream = search
                .streams
                .is_none_or(|names| names.contains(&event.stream))
                && search
                    .stream_prefix
                    .is_none_or(|prefix| event.stream.starts_with(prefix));
            if wanted_stream && pattern.matches(&event.message) {
                found.push(event);
                if found.len() == search.limit {
                    return Ok((found, true));
                }
            }
        }
        if done {
            return Ok((found, false));
        }
    }
}

/// A metric filter: lines matching its pattern add to a metric.
#[derive(Debug, Clone)]
pub struct MetricFilter {
    pub name: String,
    pub pattern_text: String,
    pub pattern: Pattern,
    /// `[{metricName, metricNamespace, metricValue, defaultValue, unit,
    /// dimensions}]`, as the API has them.
    pub metrics: Vec<Value>,
    pub created: u64,
}

impl MetricFilter {
    fn datum(&self, message: &str, at: u64) -> Vec<Datum> {
        if !self.pattern.matches(message) {
            return Vec::new();
        }
        self.metrics
            .iter()
            .filter_map(|m| {
                let value = self
                    .pattern
                    .value(message, m["metricValue"].as_str().unwrap_or("1"))?;
                let dimensions: Vec<(String, String)> = m["dimensions"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| {
                        let field = v.as_str()?;
                        let value = match field.strip_prefix('$') {
                            Some(_) => self.pattern.text_of(message, field)?,
                            None => field.to_owned(),
                        };
                        Some((k.clone(), value))
                    })
                    .collect();
                let pairs: Vec<(&str, &str)> = dimensions
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                Some(Datum::value(
                    m["metricNamespace"].as_str()?,
                    m["metricName"].as_str()?,
                    &pairs,
                    m["unit"].as_str().unwrap_or("None"),
                    at / 1000,
                    value,
                ))
            })
            .collect()
    }
}

impl Pattern {
    /// A field's text in a matched line, for a metric's dimension.
    fn text_of(&self, message: &str, field: &str) -> Option<String> {
        self.value(message, field)
            .map(|n| n.to_string())
            .or_else(|| {
                let path = field.strip_prefix("$.")?;
                let value: Value = serde_json::from_str(message.trim()).ok()?;
                let found = path.split('.').try_fold(&value, |v, k| v.get(k))?;
                found.as_str().map(str::to_owned)
            })
    }
}

pub fn put_metric_filter(
    db: &Connection,
    region: &str,
    grp: &str,
    name: &str,
    pattern: &str,
    metrics: &[Value],
    now: u64,
) -> Result<(), Problem> {
    Pattern::parse(pattern).map_err(Problem::Invalid)?;
    group(db, region, grp)?;
    db.execute(
        "INSERT INTO log_metric_filters (region, grp, name, pattern, metrics, created)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (region, grp, name) DO UPDATE SET pattern = ?4, metrics = ?5",
        params![
            region,
            grp,
            name,
            pattern,
            Value::Array(metrics.to_vec()).to_string(),
            now
        ],
    )?;
    Ok(())
}

pub fn delete_metric_filter(
    db: &Connection,
    region: &str,
    grp: &str,
    name: &str,
) -> Result<(), Problem> {
    group(db, region, grp)?;
    let gone = db.execute(
        "DELETE FROM log_metric_filters WHERE region = ?1 AND grp = ?2 AND name = ?3",
        params![region, grp, name],
    )?;
    if gone == 0 {
        return Err(Problem::NoFilter(name.to_owned()));
    }
    Ok(())
}

/// The group's metric filters; every group's when `grp` is empty.
pub fn metric_filters(
    db: &Connection,
    region: &str,
    grp: &str,
) -> Result<Vec<MetricFilter>, Problem> {
    Ok(metric_filters_with_groups(db, region, grp)?
        .into_iter()
        .map(|(_, f)| f)
        .collect())
}

/// The same, each with its group's name.
pub fn metric_filters_with_groups(
    db: &Connection,
    region: &str,
    grp: &str,
) -> Result<Vec<(String, MetricFilter)>, Problem> {
    let mut statement = db.prepare(
        "SELECT grp, name, pattern, metrics, created FROM log_metric_filters
         WHERE region = ?1 AND (?2 = '' OR grp = ?2) ORDER BY grp, name",
    )?;
    let rows = statement
        .query_map(params![region, grp], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, u64>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(grp, name, pattern, metrics, created)| {
            Some((
                grp,
                MetricFilter {
                    name,
                    pattern: Pattern::parse(&pattern).ok()?,
                    pattern_text: pattern,
                    metrics: serde_json::from_str(&metrics).unwrap_or_default(),
                    created,
                },
            ))
        })
        .collect())
}

/// A query that ran, with what it found.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryRun {
    pub id: String,
    pub groups: Vec<String>,
    pub query: String,
    pub created: u64,
    pub status: String,
    pub rows: Vec<Vec<(String, String)>>,
    pub matched: u64,
    pub scanned: u64,
    pub bytes: u64,
}

/// Runs a query over the groups' lines between two times (ms), and keeps
/// what it found under `id`.
#[allow(clippy::too_many_arguments)]
pub fn run_query(
    db: &Connection,
    region: &str,
    id: &str,
    groups: &[String],
    text: &str,
    span: (u64, u64),
    limit: Option<usize>,
    now: u64,
) -> Result<(), Problem> {
    let mut query_text = text.to_owned();
    if let Some(limit) = limit {
        query_text.push_str(&format!(" | limit {limit}"));
    }
    let query = Query::parse(&query_text).map_err(Problem::Invalid)?;
    for grp in groups {
        group(db, region, grp)?;
    }
    let mut rows = Vec::new();
    let mut bytes = 0u64;
    let mut statement = db.prepare(
        "SELECT id, stream, at, ingested, message FROM log_events
         WHERE region = ?1 AND grp = ?2 AND at >= ?3 AND at <= ?4 ORDER BY at, id",
    )?;
    for grp in groups {
        let events = statement
            .query_map(params![region, grp, span.0, span.1], event_from)?
            .collect::<Result<Vec<_>, _>>()?;
        for event in events {
            bytes += event.message.len() as u64;
            rows.push(query::row(
                &[
                    ("@timestamp", json!(event.at)),
                    ("@ingestionTime", json!(event.ingested)),
                    ("@logStream", json!(event.stream)),
                    ("@log", json!(format!("{}:{grp}", crate::ACCOUNT))),
                    ("@ptr", json!(format!("{grp}/{}", event.id))),
                ],
                &event.message,
            ));
        }
    }
    let scanned = rows.len();
    let results = query.run(rows);
    let encoded: Vec<Value> = results
        .rows
        .iter()
        .map(|row| {
            Value::Array(
                row.iter()
                    .map(|(field, value)| json!({ "field": field, "value": value }))
                    .collect(),
            )
        })
        .collect();
    db.execute(
        "INSERT INTO log_queries (id, region, groups, query, created, status, results, matched, scanned, bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, 'Complete', ?6, ?7, ?8, ?9)",
        params![
            id,
            region,
            json!(groups).to_string(),
            text,
            now,
            Value::Array(encoded).to_string(),
            results.matched as i64,
            scanned as i64,
            bytes as i64
        ],
    )?;
    Ok(())
}

fn query_from(row: &rusqlite::Row) -> rusqlite::Result<QueryRun> {
    let groups: String = row.get(1)?;
    let results: String = row.get(5)?;
    let rows = serde_json::from_str::<Vec<Vec<Value>>>(&results)
        .unwrap_or_default()
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|cell| {
                    (
                        cell["field"].as_str().unwrap_or_default().to_owned(),
                        cell["value"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        })
        .collect();
    Ok(QueryRun {
        id: row.get(0)?,
        groups: serde_json::from_str(&groups).unwrap_or_default(),
        query: row.get(2)?,
        created: row.get(3)?,
        status: row.get(4)?,
        rows,
        matched: row.get(6)?,
        scanned: row.get(7)?,
        bytes: row.get(8)?,
    })
}

const QUERY_COLUMNS: &str = "id, groups, query, created, status, results, matched, scanned, bytes";

pub fn query_run(db: &Connection, region: &str, id: &str) -> Result<QueryRun, Problem> {
    db.query_row(
        &format!("SELECT {QUERY_COLUMNS} FROM log_queries WHERE region = ?1 AND id = ?2"),
        params![region, id],
        query_from,
    )
    .optional()?
    .ok_or_else(|| Problem::NoQuery(id.to_owned()))
}

/// The queries that ran, newest first.
pub fn query_runs(db: &Connection, region: &str) -> Result<Vec<QueryRun>, Problem> {
    let mut statement = db.prepare(&format!(
        "SELECT {QUERY_COLUMNS} FROM log_queries WHERE region = ?1 ORDER BY created DESC"
    ))?;
    Ok(statement
        .query_map(params![region], query_from)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Drops lines older than their group keeps, and queries older than a day.
pub fn forget(store: &Store, now: u64) -> Result<(), String> {
    let db = store.db();
    db.execute(
        "DELETE FROM log_events WHERE EXISTS (
            SELECT 1 FROM log_groups g
            WHERE g.region = log_events.region AND g.name = log_events.grp
              AND g.retention IS NOT NULL AND log_events.at < ?1 - g.retention * 86400000
         )",
        params![now as i64],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "DELETE FROM log_queries WHERE created < ?1",
        params![now.saturating_sub(86_400_000) as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        crate::metrics::records::init(&store).unwrap();
        store
    }

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn groups_streams_and_lines() {
        let store = store();
        let db = store.db();
        create_group(&db, "r", "/app", NOW, "STANDARD", None, &Map::new()).unwrap();
        assert_eq!(
            create_group(&db, "r", "/app", NOW, "STANDARD", None, &Map::new()),
            Err(Problem::Exists("/app".into()))
        );
        assert!(matches!(
            create_group(&db, "r", "bad name", NOW, "STANDARD", None, &Map::new()),
            Err(Problem::Invalid(_))
        ));
        create_stream(&db, "r", "/app", "s1", NOW).unwrap();
        let lines: Vec<(u64, String)> = (0..5)
            .map(|i| (NOW - 1000 + i, format!("line {i}")))
            .collect();
        put(&db, "r", "/app", "s1", &lines, NOW).unwrap();
        assert!(matches!(
            put(
                &db,
                "r",
                "/app",
                "s1",
                &[(NOW, "b".into()), (NOW - 1, "a".into())],
                NOW
            ),
            Err(Problem::Invalid(_))
        ));
        let (rejected, _) = put(
            &db,
            "r",
            "/app",
            "s1",
            &[(NOW - 30 * 86_400_000, "old".into())],
            NOW,
        )
        .unwrap();
        assert_eq!(rejected.too_old_until, Some(1));

        let head = read(&db, "r", "/app", "s1", (None, None), Place::Head, 2).unwrap();
        assert_eq!(
            head.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(),
            ["line 0", "line 1"]
        );
        let next = read(
            &db,
            "r",
            "/app",
            "s1",
            (None, None),
            Place::After(head[1].id),
            10,
        )
        .unwrap();
        assert_eq!(next.len(), 3);
        let tail = read(&db, "r", "/app", "s1", (None, None), Place::Tail, 2).unwrap();
        assert_eq!(
            tail.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(),
            ["line 3", "line 4"]
        );

        let stream = stream(&db, "r", "/app", "s1").unwrap();
        assert_eq!(stream.first_event, Some(NOW - 1000));
        assert_eq!(stream.last_event, Some(NOW - 996));
        assert!(group(&db, "r", "/app").unwrap().bytes > 0);

        let pattern = Pattern::parse("\"line 3\"").unwrap();
        let search_all = Search {
            limit: 10,
            ..Search::default()
        };
        let (found, more) = search(&db, "r", "/app", &pattern, &search_all).unwrap();
        assert_eq!((found.len(), more), (1, false));

        delete_group(&db, "r", "/app").unwrap();
        assert_eq!(
            group(&db, "r", "/app"),
            Err(Problem::NoGroup("/app".into()))
        );
    }

    #[test]
    fn metric_filters_count_and_queries_run() {
        let store = store();
        {
            let db = store.db();
            create_group(&db, "r", "/app", NOW, "STANDARD", None, &Map::new()).unwrap();
            put_metric_filter(
                &db,
                "r",
                "/app",
                "errors",
                "{ $.level = \"error\" }",
                &[json!({"metricName": "Errors", "metricNamespace": "App", "metricValue": "1"})],
                NOW,
            )
            .unwrap();
        }
        let now = crate::clock::now_millis();
        append(
            &store,
            "r",
            "/app",
            "s",
            &[
                (now - 1000, r#"{"level":"error"}"#.into()),
                (now - 900, r#"{"level":"info"}"#.into()),
            ],
        )
        .unwrap();
        let series = crate::metrics::records::find(&store, "App", "Errors", &[]).unwrap();
        assert!(series.is_some());

        let db = store.db();
        run_query(
            &db,
            "r",
            "q1",
            &["/app".into()],
            "filter level = 'error' | stats count(*) as n",
            (0, u64::MAX / 2),
            None,
            NOW,
        )
        .unwrap();
        let run = query_run(&db, "r", "q1").unwrap();
        assert_eq!(run.rows, vec![vec![("n".to_owned(), "1".to_owned())]]);
        assert_eq!((run.matched, run.scanned), (1, 2));
    }
}
