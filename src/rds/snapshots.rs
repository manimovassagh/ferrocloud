//! DB snapshots: copies of an instance's data, which new instances start
//! from. Taken by the runner; these keep their records.

use serde_json::json;

use super::records;
use super::{Ctx, checks, instances, internal, xml};
use crate::databases::records as core;
use crate::databases::{
    AVAILABLE, BACKING_UP, CREATING, DELETING, Database, FAILED, STOPPED, Snapshot,
};
use crate::protocol::Fault;

fn not_found(id: &str) -> Fault {
    Fault::new(
        404,
        "DBSnapshotNotFound",
        format!("DBSnapshot {id} not found."),
    )
}

/// The snapshot named, or RDS's error; one being deleted is gone.
pub fn found(ctx: &Ctx, id: &str) -> Result<Snapshot, Fault> {
    let id = id.rsplit(':').next().unwrap_or(id).to_ascii_lowercase();
    core::snapshot(ctx.store, &id)
        .map_err(internal)?
        .filter(|s| s.status != DELETING)
        .ok_or_else(|| not_found(&id))
}

fn written(ctx: &Ctx, snap: &Snapshot) -> Result<String, Fault> {
    let tags = records::tags(ctx.store, &snap.resource).map_err(Fault::internal)?;
    Ok(xml::snapshot(snap, &tags))
}

/// Makes a snapshot's record, to be taken by the runner: its tags those
/// given, and the instance's when it copies them to snapshots.
pub fn make(
    ctx: &Ctx,
    db: &Database,
    id: &str,
    tags: &[(String, String)],
) -> Result<Snapshot, Fault> {
    let id = checks::identifier("DBSnapshotIdentifier", id)?;
    if core::snapshot(ctx.store, &id).map_err(internal)?.is_some() {
        return Err(Fault::bad_request(
            "DBSnapshotAlreadyExists",
            format!(
                "Cannot create the snapshot because a snapshot with the identifier {id} already exists."
            ),
        ));
    }
    let d = &db.details;
    let snap = Snapshot {
        id: id.clone(),
        database: db.id.clone(),
        engine: db.engine.clone(),
        version: db.version.clone(),
        user: db.user.clone(),
        password: db.password.clone(),
        root_password: db.root_password.clone(),
        database_name: db.database.clone(),
        port: db.port,
        status: CREATING.to_owned(),
        progress: 0,
        created: crate::clock::now_millis(),
        resource: ctx.arn("snapshot", &id),
        details: json!({
            "class": d["class"],
            "storage": d["storage"],
            "storage_type": d["storage_type"],
            "az": d["az"],
            "encrypted": d["encrypted"],
            "resource_id": d["resource_id"],
            "security_groups": d["security_groups"],
            "instance_created": db.created,
        }),
    };
    core::insert_snapshot(ctx.store, &snap).map_err(internal)?;
    let mut all = Vec::new();
    if db.details["copy_tags"].as_bool() == Some(true) {
        all = records::tags(ctx.store, &db.resource).map_err(Fault::internal)?;
    }
    all.extend_from_slice(tags);
    records::add_tags(ctx.store, &snap.resource, &all).map_err(Fault::internal)?;
    Ok(snap)
}

pub fn create(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let db = instances::found(ctx, p.required("DBInstanceIdentifier")?)?;
    if db.status != AVAILABLE && db.status != STOPPED {
        return Err(Fault::bad_request(
            "InvalidDBInstanceState",
            format!(
                "Cannot create a snapshot because the database instance {} is not currently in the available state.",
                db.id
            ),
        ));
    }
    let snap = make(
        ctx,
        &db,
        p.required("DBSnapshotIdentifier")?,
        &p.named_tags("Tags", "Tag"),
    )?;
    core::move_database(ctx.store, &db.id, &[AVAILABLE], BACKING_UP, "").map_err(internal)?;
    written(ctx, &snap)
}

pub fn describe(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let mut found: Vec<Snapshot> = match p.get("DBSnapshotIdentifier").filter(|i| !i.is_empty()) {
        Some(id) => vec![self::found(ctx, id)?],
        None => core::snapshots(ctx.store)
            .map_err(internal)?
            .into_iter()
            .filter(|s| s.status != DELETING)
            .collect(),
    };
    if let Some(db) = p.get("DBInstanceIdentifier").filter(|i| !i.is_empty()) {
        let db = db.rsplit(':').next().unwrap_or(db).to_ascii_lowercase();
        found.retain(|s| s.database == db);
    }
    // Only manual snapshots are taken.
    if p.get("SnapshotType")
        .is_some_and(|t| !t.is_empty() && t != "manual")
    {
        found.clear();
    }
    let items: Result<String, Fault> = found.iter().map(|s| written(ctx, s)).collect();
    Ok(format!("<DBSnapshots>{}</DBSnapshots>", items?))
}

pub fn delete(ctx: &Ctx) -> Result<String, Fault> {
    let snap = found(ctx, ctx.params.required("DBSnapshotIdentifier")?)?;
    if snap.status != AVAILABLE && snap.status != FAILED {
        return Err(Fault::bad_request(
            "InvalidDBSnapshotState",
            format!(
                "Cannot delete the snapshot {} because it is not in available state.",
                snap.id
            ),
        ));
    }
    let mut gone = snap.clone();
    core::change_snapshot(ctx.store, &snap.id, |s| {
        s.status = DELETING.to_owned();
        true
    })
    .map_err(internal)?;
    let xml = {
        gone.status = "deleted".to_owned();
        written(ctx, &gone)?
    };
    records::forget(ctx.store, &snap.resource).map_err(Fault::internal)?;
    Ok(xml)
}
