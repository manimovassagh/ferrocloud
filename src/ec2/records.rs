//! What EC2 keeps, in SQLite: each resource (VPC, subnet, security group…)
//! as one JSON document in EC2's own shape, by its ID, its kind and the
//! region it's in.

use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::store::Store;

pub fn init(store: &Store) -> Result<(), String> {
    store
        .db()
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS ec2_resources (
                id      TEXT PRIMARY KEY,
                kind    TEXT NOT NULL,
                region  TEXT NOT NULL,
                body    TEXT NOT NULL,
                created INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS ec2_resources_kind ON ec2_resources (region, kind, created);",
        )
        .map_err(|e| e.to_string())
}

/// The kinds of resource, as `DescribeTags` names them.
pub const VPC: &str = "vpc";
pub const SUBNET: &str = "subnet";
pub const SECURITY_GROUP: &str = "security-group";
pub const INTERNET_GATEWAY: &str = "internet-gateway";
pub const ROUTE_TABLE: &str = "route-table";
pub const NETWORK_ACL: &str = "network-acl";
pub const DHCP_OPTIONS: &str = "dhcp-options";
pub const NETWORK_INTERFACE: &str = "network-interface";
pub const INSTANCE: &str = "instance";
pub const KEY_PAIR: &str = "key-pair";
pub const VOLUME: &str = "volume";

/// A new ID: `prefix-` and 17 hex digits, as AWS's look.
pub fn new_id(prefix: &str) -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let a = RandomState::new().hash_one(n);
    let b = RandomState::new().hash_one(a);
    format!("{prefix}-{:016x}{:x}", a, b & 0xf)
}

/// The kind an ID's prefix says, for the IDs `CreateTags` is given.
pub fn kind_of(id: &str) -> Option<&'static str> {
    let prefix = id.split('-').next()?;
    Some(match prefix {
        "vpc" => VPC,
        "subnet" => SUBNET,
        "sg" => SECURITY_GROUP,
        "igw" => INTERNET_GATEWAY,
        "rtb" => ROUTE_TABLE,
        "acl" => NETWORK_ACL,
        "dopt" => DHCP_OPTIONS,
        "eni" => NETWORK_INTERFACE,
        "i" => INSTANCE,
        "key" => KEY_PAIR,
        "vol" => VOLUME,
        _ => return None,
    })
}

/// Keeps a new resource.
pub fn add(store: &Store, kind: &str, region: &str, id: &str, body: &Value) -> Result<(), String> {
    static ORDER: AtomicU64 = AtomicU64::new(0);
    // In the order made, even for two in one millisecond.
    let created = crate::clock::now_millis() as i64 * 1000
        + (ORDER.fetch_add(1, Ordering::Relaxed) % 1000) as i64;
    store
        .db()
        .execute(
            "INSERT INTO ec2_resources (id, kind, region, body, created) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, kind, region, body.to_string(), created],
        )
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Writes a resource that's there again, changed.
pub fn put(store: &Store, id: &str, body: &Value) -> Result<(), String> {
    store
        .db()
        .execute(
            "UPDATE ec2_resources SET body = ?2 WHERE id = ?1",
            params![id, body.to_string()],
        )
        .map(drop)
        .map_err(|e| e.to_string())
}

/// One resource of `kind` in `region`, by its ID.
pub fn get(store: &Store, kind: &str, region: &str, id: &str) -> Result<Option<Value>, String> {
    store
        .db()
        .query_row(
            "SELECT body FROM ec2_resources WHERE id = ?1 AND kind = ?2 AND region = ?3",
            params![id, kind, region],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map(|body| body.and_then(|b| serde_json::from_str(&b).ok()))
        .map_err(|e| e.to_string())
}

/// Every resource of `kind` in `region`, oldest first.
pub fn all(store: &Store, kind: &str, region: &str) -> Result<Vec<Value>, String> {
    bodies(
        store,
        "SELECT body FROM ec2_resources WHERE kind = ?1 AND region = ?2 ORDER BY created",
        params![kind, region],
    )
}

/// Every resource of `kind`, in any region, for the console.
pub fn everywhere(store: &Store, kind: &str) -> Result<Vec<(String, Value)>, String> {
    let db = store.db();
    let mut query = db
        .prepare("SELECT region, body FROM ec2_resources WHERE kind = ?1 ORDER BY region, created")
        .map_err(|e| e.to_string())?;
    let rows: Vec<(String, String)> = query
        .query_map([kind], |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .filter_map(|(region, body)| Some((region, serde_json::from_str(&body).ok()?)))
        .collect())
}

/// Every resource in `region`, with its kind: what `DescribeTags` reads.
pub fn every_kind(store: &Store, region: &str) -> Result<Vec<(String, Value)>, String> {
    let db = store.db();
    let mut query = db
        .prepare("SELECT kind, body FROM ec2_resources WHERE region = ?1 ORDER BY created")
        .map_err(|e| e.to_string())?;
    let rows: Vec<(String, String)> = query
        .query_map([region], |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .filter_map(|(kind, body)| Some((kind, serde_json::from_str(&body).ok()?)))
        .collect())
}

pub fn remove(store: &Store, id: &str) -> Result<(), String> {
    store
        .db()
        .execute("DELETE FROM ec2_resources WHERE id = ?1", [id])
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Whether `region` has any resource at all yet (its default VPC is made
/// the first time it's asked about).
pub fn has_any(store: &Store, region: &str) -> Result<bool, String> {
    store
        .db()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM ec2_resources WHERE region = ?1)",
            [region],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())
}

fn bodies(store: &Store, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Value>, String> {
    let db = store.db();
    let mut query = db.prepare(sql).map_err(|e| e.to_string())?;
    let bodies: Vec<String> = query
        .query_map(params, |row| row.get(0))
        .and_then(Iterator::collect)
        .map_err(|e| e.to_string())?;
    Ok(bodies
        .iter()
        .filter_map(|b| serde_json::from_str(b).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_resources_by_kind_and_region() {
        let store = Store::open(None).unwrap();
        init(&store).unwrap();
        let id = new_id("vpc");
        assert!(id.starts_with("vpc-") && id.len() == 21);
        assert_ne!(id, new_id("vpc"));
        assert_eq!(kind_of(&id), Some(VPC));
        assert_eq!(kind_of("i-123"), Some(INSTANCE));
        assert_eq!(kind_of("ami-123"), None);

        add(&store, VPC, "us-east-1", &id, &json!({"vpcId": id})).unwrap();
        add(
            &store,
            VPC,
            "us-east-1",
            "vpc-2",
            &json!({"vpcId": "vpc-2"}),
        )
        .unwrap();
        add(&store, SUBNET, "eu-west-1", "subnet-1", &json!({})).unwrap();
        assert_eq!(all(&store, VPC, "us-east-1").unwrap().len(), 2);
        assert!(all(&store, VPC, "eu-west-1").unwrap().is_empty());
        assert!(get(&store, VPC, "eu-west-1", &id).unwrap().is_none());

        put(&store, &id, &json!({"vpcId": id, "state": "available"})).unwrap();
        assert_eq!(
            get(&store, VPC, "us-east-1", &id).unwrap().unwrap()["state"],
            "available"
        );
        remove(&store, &id).unwrap();
        assert_eq!(all(&store, VPC, "us-east-1").unwrap()[0]["vpcId"], "vpc-2");
        assert!(has_any(&store, "eu-west-1").unwrap());
        assert!(!has_any(&store, "ap-south-1").unwrap());
        assert_eq!(everywhere(&store, SUBNET).unwrap()[0].0, "eu-west-1");
        assert_eq!(every_kind(&store, "us-east-1").unwrap()[0].0, VPC);
    }
}
