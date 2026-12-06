//! Tables and their items in SQLite. An item is kept once, under its key
//! texts; each secondary index keeps rows pointing back to the items it
//! holds, so reading a partition of an index is one lookup. Items past
//! their expiry time are swept before a table is read.
//!
//! Functions take a connection, so a caller can do several in one
//! transaction (a conditional write, a transaction of many items).

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::value::{Item, Value, item_from_json, item_size, item_to_json};
use crate::store::Store;

/// The largest item, in bytes.
pub const MAX_ITEM: usize = 400 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NoTable(String),
    Exists(String),
    /// The request asks for something the table's rules don't allow.
    Invalid(String),
    Internal(String),
}

impl From<rusqlite::Error> for Problem {
    fn from(e: rusqlite::Error) -> Self {
        Problem::Internal(e.to_string())
    }
}

/// One attribute of a key, and its type (`S`, `N` or `B`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPart {
    pub name: String,
    pub kind: String,
}

/// What an index keeps of each item besides the keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keep {
    All,
    KeysOnly,
    Include(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub name: String,
    pub hash: KeyPart,
    pub range: Option<KeyPart>,
    pub keep: Keep,
    /// Global (its own partition key) or local (the table's).
    pub global: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Schema {
    pub hash: KeyPart,
    pub range: Option<KeyPart>,
    pub indexes: Vec<Index>,
    /// The attribute holding each item's expiry time, in seconds since
    /// 1970, when expiry is on.
    pub expiry: Option<String>,
    /// Whatever else the service keeps about the table.
    pub details: serde_json::Value,
}

impl Schema {
    /// The names of the table's key attributes.
    pub fn key_names(&self) -> Vec<&str> {
        std::iter::once(self.hash.name.as_str())
            .chain(self.range.as_ref().map(|r| r.name.as_str()))
            .collect()
    }

    pub fn index(&self, name: &str) -> Option<&Index> {
        self.indexes.iter().find(|i| i.name == name)
    }

    /// The names of an index's own key attributes and the table's.
    pub fn index_key_names<'a>(&'a self, index: &'a Index) -> Vec<&'a str> {
        let mut names = self.key_names();
        for part in std::iter::once(&index.hash).chain(index.range.as_ref()) {
            if !names.contains(&part.name.as_str()) {
                names.push(&part.name);
            }
        }
        names
    }

    /// What an index keeps of an item.
    pub fn kept(&self, index: &Index, item: &Item) -> Item {
        match &index.keep {
            Keep::All => item.clone(),
            keep => {
                let mut names: Vec<&str> = self.index_key_names(index);
                if let Keep::Include(more) = keep {
                    names.extend(more.iter().map(String::as_str));
                }
                item.iter()
                    .filter(|(k, _)| names.contains(&k.as_str()))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            }
        }
    }
}

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS tables_list (
                 name TEXT PRIMARY KEY,
                 schema TEXT NOT NULL,
                 created INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS tables_items (
                 tbl TEXT NOT NULL,
                 hash TEXT NOT NULL,
                 range TEXT NOT NULL,
                 item TEXT NOT NULL,
                 size INTEGER NOT NULL,
                 expires INTEGER,
                 PRIMARY KEY (tbl, hash, range)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS tables_items_expiry
                 ON tables_items (tbl, expires) WHERE expires IS NOT NULL;
             CREATE TABLE IF NOT EXISTS tables_index_rows (
                 tbl TEXT NOT NULL,
                 idx TEXT NOT NULL,
                 hash TEXT NOT NULL,
                 range TEXT NOT NULL,
                 base_hash TEXT NOT NULL,
                 base_range TEXT NOT NULL,
                 PRIMARY KEY (tbl, idx, hash, range, base_hash, base_range)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS tables_index_rows_base
                 ON tables_index_rows (tbl, base_hash, base_range);",
        )
        .map_err(|e| e.to_string())
}

pub fn create(db: &Connection, name: &str, schema: &Schema, now: u64) -> Result<(), Problem> {
    let text = serde_json::to_string(schema).map_err(|e| Problem::Internal(e.to_string()))?;
    let added = db.execute(
        "INSERT OR IGNORE INTO tables_list (name, schema, created) VALUES (?1, ?2, ?3)",
        params![name, text, now as i64],
    )?;
    if added == 0 {
        return Err(Problem::Exists(name.to_owned()));
    }
    Ok(())
}

/// A table's schema and when it was created.
pub fn load(db: &Connection, name: &str) -> Result<(Schema, u64), Problem> {
    let row: Option<(String, i64)> = db
        .query_row(
            "SELECT schema, created FROM tables_list WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (text, created) = row.ok_or_else(|| Problem::NoTable(name.to_owned()))?;
    let schema = serde_json::from_str(&text).map_err(|e| Problem::Internal(e.to_string()))?;
    Ok((schema, created as u64))
}

pub fn save(db: &Connection, name: &str, schema: &Schema) -> Result<(), Problem> {
    let text = serde_json::to_string(schema).map_err(|e| Problem::Internal(e.to_string()))?;
    db.execute(
        "UPDATE tables_list SET schema = ?2 WHERE name = ?1",
        params![name, text],
    )?;
    Ok(())
}

/// Every table's name, in order.
pub fn names(db: &Connection) -> Result<Vec<String>, Problem> {
    let mut query = db.prepare("SELECT name FROM tables_list ORDER BY name")?;
    let names = query
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(names)
}

pub fn remove(db: &Connection, name: &str) -> Result<(), Problem> {
    db.execute("DELETE FROM tables_index_rows WHERE tbl = ?1", [name])?;
    db.execute("DELETE FROM tables_items WHERE tbl = ?1", [name])?;
    db.execute("DELETE FROM tables_list WHERE name = ?1", [name])?;
    Ok(())
}

/// How many items a table holds, and their size in bytes.
pub fn stats(db: &Connection, name: &str) -> Result<(u64, u64), Problem> {
    let (count, size): (i64, i64) = db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM tables_items WHERE tbl = ?1",
        [name],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok((count as u64, size as u64))
}

/// How many items an index holds, and their size in bytes.
pub fn index_stats(db: &Connection, name: &str, index: &str) -> Result<(u64, u64), Problem> {
    let (count, size): (i64, i64) = db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(i.size), 0) FROM tables_index_rows x
         JOIN tables_items i ON i.tbl = x.tbl AND i.hash = x.base_hash AND i.range = x.base_range
         WHERE x.tbl = ?1 AND x.idx = ?2",
        [name, index],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok((count as u64, size as u64))
}

/// The key text of one key attribute, checked against its type.
fn part_text(part: &KeyPart, item: &Item, what: &str) -> Result<String, Problem> {
    let value = item.get(&part.name).ok_or_else(|| {
        Problem::Invalid(format!(
            "One or more parameter values were invalid: Missing the key {} in the {what}",
            part.name
        ))
    })?;
    if value.kind() != part.kind {
        return Err(Problem::Invalid(format!(
            "One or more parameter values were invalid: Type mismatch for key {} expected: {} actual: {}",
            part.name,
            part.kind,
            value.kind()
        )));
    }
    let empty = matches!(value, Value::S(s) if s.is_empty())
        || matches!(value, Value::B(b) if b.is_empty());
    if empty {
        return Err(Problem::Invalid(format!(
            "One or more parameter values are not valid. The AttributeValue for a key attribute cannot contain an empty {} value. Key: {}",
            if part.kind == "S" { "string" } else { "binary" },
            part.name
        )));
    }
    value
        .key_text()
        .ok_or_else(|| Problem::Invalid("key attributes must be S, N or B".into()))
}

/// The texts an item is stored under.
pub fn item_key(schema: &Schema, item: &Item) -> Result<(String, String), Problem> {
    let hash = part_text(&schema.hash, item, "item")?;
    let range = match &schema.range {
        Some(part) => part_text(part, item, "item")?,
        None => String::new(),
    };
    Ok((hash, range))
}

/// The texts a key names, which must have the key's attributes and no
/// others.
pub fn exact_key(schema: &Schema, key: &Item) -> Result<(String, String), Problem> {
    let names = schema.key_names();
    if key.len() != names.len() || !names.iter().all(|n| key.contains_key(*n)) {
        return Err(Problem::Invalid(
            "The provided key element does not match the schema".into(),
        ));
    }
    item_key(schema, key)
}

/// The key attributes of an item.
pub fn key_of(schema: &Schema, item: &Item) -> Item {
    schema
        .key_names()
        .into_iter()
        .filter_map(|n| item.get(n).map(|v| (n.to_owned(), v.clone())))
        .collect()
}

pub fn get(db: &Connection, name: &str, hash: &str, range: &str) -> Result<Option<Item>, Problem> {
    let text: Option<String> = db
        .query_row(
            "SELECT item FROM tables_items WHERE tbl = ?1 AND hash = ?2 AND range = ?3",
            [name, hash, range],
            |r| r.get(0),
        )
        .optional()?;
    text.map(|t| parse(&t)).transpose()
}

fn parse(text: &str) -> Result<Item, Problem> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|e| Problem::Internal(e.to_string()))?;
    let object = json
        .as_object()
        .ok_or_else(|| Problem::Internal("stored item isn't an object".into()))?;
    item_from_json(object).map_err(Problem::Internal)
}

/// Checks an item can be stored: its keys, its size, and the types of
/// the index keys it has.
pub fn check(schema: &Schema, item: &Item) -> Result<(String, String), Problem> {
    let key = item_key(schema, item)?;
    if item_size(item) > MAX_ITEM {
        return Err(Problem::Invalid(
            "Item size has exceeded the maximum allowed size".into(),
        ));
    }
    for index in &schema.indexes {
        for part in std::iter::once(&index.hash).chain(index.range.as_ref()) {
            if let Some(value) = item.get(&part.name)
                && value.kind() != part.kind
            {
                return Err(Problem::Invalid(format!(
                    "One or more parameter values were invalid: Type mismatch for Index Key {} Expected: {} Actual: {} IndexName: {}",
                    part.name,
                    part.kind,
                    value.kind(),
                    index.name
                )));
            }
        }
    }
    Ok(key)
}

/// Stores an item, replacing the one with its key.
pub fn put(db: &Connection, name: &str, schema: &Schema, item: &Item) -> Result<(), Problem> {
    let (hash, range) = check(schema, item)?;
    let expires = schema
        .expiry
        .as_ref()
        .and_then(|attr| match item.get(attr) {
            Some(Value::N(n)) => n.as_i64(),
            _ => None,
        });
    db.execute(
        "INSERT OR REPLACE INTO tables_items (tbl, hash, range, item, size, expires)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            name,
            hash,
            range,
            item_to_json(item).to_string(),
            item_size(item) as i64,
            expires
        ],
    )?;
    db.execute(
        "DELETE FROM tables_index_rows WHERE tbl = ?1 AND base_hash = ?2 AND base_range = ?3",
        [name, &hash, &range],
    )?;
    for index in &schema.indexes {
        index_row(db, name, index, item, &hash, &range)?;
    }
    Ok(())
}

fn index_row(
    db: &Connection,
    name: &str,
    index: &Index,
    item: &Item,
    hash: &str,
    range: &str,
) -> Result<(), Problem> {
    let Some(index_hash) = item.get(&index.hash.name).and_then(Value::key_text) else {
        return Ok(());
    };
    let index_range = match &index.range {
        Some(part) => match item.get(&part.name).and_then(Value::key_text) {
            Some(text) => text,
            None => return Ok(()),
        },
        None => String::new(),
    };
    db.execute(
        "INSERT OR REPLACE INTO tables_index_rows (tbl, idx, hash, range, base_hash, base_range)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![name, index.name, index_hash, index_range, hash, range],
    )?;
    Ok(())
}

pub fn delete(db: &Connection, name: &str, hash: &str, range: &str) -> Result<(), Problem> {
    db.execute(
        "DELETE FROM tables_index_rows WHERE tbl = ?1 AND base_hash = ?2 AND base_range = ?3",
        [name, hash, range],
    )?;
    db.execute(
        "DELETE FROM tables_items WHERE tbl = ?1 AND hash = ?2 AND range = ?3",
        [name, hash, range],
    )?;
    Ok(())
}

/// The items with one partition key, in the table or in an index.
pub fn partition(
    db: &Connection,
    name: &str,
    index: Option<&str>,
    hash: &str,
) -> Result<Vec<Item>, Problem> {
    let texts: Vec<String> = match index {
        None => {
            let mut q =
                db.prepare_cached("SELECT item FROM tables_items WHERE tbl = ?1 AND hash = ?2")?;
            q.query_map([name, hash], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        }
        Some(index) => {
            let mut q = db.prepare_cached(
                "SELECT i.item FROM tables_index_rows x
                 JOIN tables_items i ON i.tbl = x.tbl AND i.hash = x.base_hash AND i.range = x.base_range
                 WHERE x.tbl = ?1 AND x.idx = ?2 AND x.hash = ?3",
            )?;
            q.query_map([name, index, hash], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        }
    };
    texts.iter().map(|t| parse(t)).collect()
}

/// Where an item stands in a scan: the texts it's ordered by.
pub fn position(
    schema: &Schema,
    index: Option<&Index>,
    item: &Item,
) -> Result<Vec<String>, Problem> {
    let (hash, range) = item_key(schema, item)?;
    Ok(match index {
        None => vec![hash, range],
        Some(index) => {
            let text = |part: &KeyPart| part_text(part, item, "key");
            let index_range = match &index.range {
                Some(part) => text(part)?,
                None => String::new(),
            };
            vec![text(&index.hash)?, index_range, hash, range]
        }
    })
}

/// Up to `limit` items of a table or index after `after`, in a fixed
/// order: the pages of a scan.
pub fn scan(
    db: &Connection,
    name: &str,
    index: Option<&str>,
    after: Option<&[String]>,
    limit: usize,
) -> Result<Vec<Item>, Problem> {
    let limit = limit as i64;
    let texts: Vec<String> = match (index, after) {
        (None, None) => {
            let mut q = db.prepare_cached(
                "SELECT item FROM tables_items WHERE tbl = ?1 ORDER BY hash, range LIMIT ?2",
            )?;
            q.query_map(params![name, limit], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        }
        (None, Some(after)) => {
            let mut q = db.prepare_cached(
                "SELECT item FROM tables_items WHERE tbl = ?1 AND (hash, range) > (?2, ?3)
                 ORDER BY hash, range LIMIT ?4",
            )?;
            q.query_map(params![name, after[0], after[1], limit], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        }
        (Some(index), after) => {
            let none = [String::new(), String::new(), String::new(), String::new()];
            let (from, after) = match after {
                Some(after) if after.len() == 4 => (1, after),
                _ => (0, &none[..]),
            };
            let mut q = db.prepare_cached(
                "SELECT i.item FROM tables_index_rows x
                 JOIN tables_items i ON i.tbl = x.tbl AND i.hash = x.base_hash AND i.range = x.base_range
                 WHERE x.tbl = ?1 AND x.idx = ?2
                   AND (?3 = 0 OR (x.hash, x.range, x.base_hash, x.base_range) > (?4, ?5, ?6, ?7))
                 ORDER BY x.hash, x.range, x.base_hash, x.base_range LIMIT ?8",
            )?;
            q.query_map(
                params![
                    name, index, from, after[0], after[1], after[2], after[3], limit
                ],
                |r| r.get(0),
            )?
            .collect::<Result<_, _>>()?
        }
    };
    texts.iter().map(|t| parse(t)).collect()
}

/// Rebuilds an index's rows from the table's items: after it's added.
pub fn build_index(db: &Connection, name: &str, index: &Index) -> Result<(), Problem> {
    drop_index(db, name, &index.name)?;
    let rows: Vec<(String, String, String)> = {
        let mut q = db.prepare("SELECT hash, range, item FROM tables_items WHERE tbl = ?1")?;
        q.query_map([name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?
    };
    for (hash, range, text) in rows {
        index_row(db, name, index, &parse(&text)?, &hash, &range)?;
    }
    Ok(())
}

pub fn drop_index(db: &Connection, name: &str, index: &str) -> Result<(), Problem> {
    db.execute(
        "DELETE FROM tables_index_rows WHERE tbl = ?1 AND idx = ?2",
        [name, index],
    )?;
    Ok(())
}

/// Works out every item's expiry again, after expiry is turned on or off.
pub fn set_expiry(db: &Connection, name: &str, attribute: Option<&str>) -> Result<(), Problem> {
    let rows: Vec<(String, String, String)> = {
        let mut q = db.prepare("SELECT hash, range, item FROM tables_items WHERE tbl = ?1")?;
        q.query_map([name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?
    };
    for (hash, range, text) in rows {
        let item = parse(&text)?;
        let expires = attribute.and_then(|a| match item.get(a) {
            Some(Value::N(n)) => n.as_i64(),
            _ => None,
        });
        db.execute(
            "UPDATE tables_items SET expires = ?4 WHERE tbl = ?1 AND hash = ?2 AND range = ?3",
            params![name, hash, range, expires],
        )?;
    }
    Ok(())
}

/// Deletes a table's items whose expiry time has passed.
pub fn sweep(db: &Connection, name: &str, now_secs: u64) -> Result<usize, Problem> {
    let now = now_secs as i64;
    db.execute(
        "DELETE FROM tables_index_rows WHERE tbl = ?1 AND (base_hash, base_range) IN
             (SELECT hash, range FROM tables_items WHERE tbl = ?1 AND expires IS NOT NULL AND expires <= ?2)",
        params![name, now],
    )?;
    let gone = db.execute(
        "DELETE FROM tables_items WHERE tbl = ?1 AND expires IS NOT NULL AND expires <= ?2",
        params![name, now],
    )?;
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(json: serde_json::Value) -> Item {
        item_from_json(json.as_object().unwrap()).unwrap()
    }

    fn schema() -> Schema {
        Schema {
            hash: KeyPart {
                name: "pk".into(),
                kind: "S".into(),
            },
            range: Some(KeyPart {
                name: "sk".into(),
                kind: "N".into(),
            }),
            indexes: vec![Index {
                name: "by_owner".into(),
                hash: KeyPart {
                    name: "owner".into(),
                    kind: "S".into(),
                },
                range: None,
                keep: Keep::KeysOnly,
                global: true,
            }],
            expiry: Some("ttl".into()),
            details: json!({}),
        }
    }

    #[test]
    fn keeps_items_by_key_and_by_index() {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        let db = store.db();
        let s = schema();
        create(&db, "t", &s, 1).unwrap();
        assert_eq!(create(&db, "t", &s, 1), Err(Problem::Exists("t".into())));
        for (sk, owner) in [("1", "ada"), ("2", "bob"), ("3", "ada")] {
            put(
                &db,
                "t",
                &s,
                &item(json!({"pk": {"S": "a"}, "sk": {"N": sk}, "owner": {"S": owner}})),
            )
            .unwrap();
        }
        assert_eq!(partition(&db, "t", None, "Sa").unwrap().len(), 3);
        assert_eq!(
            partition(&db, "t", Some("by_owner"), "Sada").unwrap().len(),
            2
        );
        assert_eq!(stats(&db, "t").unwrap().0, 3);

        let all = scan(&db, "t", None, None, 2).unwrap();
        assert_eq!(all.len(), 2);
        let after = position(&s, None, &all[1]).unwrap();
        assert_eq!(scan(&db, "t", None, Some(&after), 10).unwrap().len(), 1);

        let (hash, range) =
            exact_key(&s, &item(json!({"pk": {"S": "a"}, "sk": {"N": "2"}}))).unwrap();
        delete(&db, "t", &hash, &range).unwrap();
        assert_eq!(
            partition(&db, "t", Some("by_owner"), "Sbob").unwrap().len(),
            0
        );
        assert!(exact_key(&s, &item(json!({"pk": {"S": "a"}}))).is_err());
        assert!(
            put(
                &db,
                "t",
                &s,
                &item(json!({"pk": {"S": "a"}, "sk": {"N": "9"}, "owner": {"N": "1"}}))
            )
            .is_err()
        );
    }

    #[test]
    fn sweeps_expired_items() {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        let db = store.db();
        let s = schema();
        create(&db, "t", &s, 1).unwrap();
        put(
            &db,
            "t",
            &s,
            &item(json!({"pk": {"S": "a"}, "sk": {"N": "1"}, "ttl": {"N": "100"}})),
        )
        .unwrap();
        put(
            &db,
            "t",
            &s,
            &item(json!({"pk": {"S": "a"}, "sk": {"N": "2"}, "ttl": {"N": "300"}})),
        )
        .unwrap();
        assert_eq!(sweep(&db, "t", 200).unwrap(), 1);
        assert_eq!(stats(&db, "t").unwrap().0, 1);
    }
}
