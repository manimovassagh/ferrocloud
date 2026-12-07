//! DB instances: each a real database server, made, changed, stopped,
//! started, rebooted, deleted and restored from a snapshot. The work is
//! the runner's; these change the records and say how they are.

use serde_json::{Value, json};

use super::records::{self, PARAMETER_GROUP, SUBNET_GROUP};
use super::{Ctx, checks, combination, internal, snapshots, xml};
use crate::databases::records as core;
use crate::databases::{
    AVAILABLE, CREATING, DELETING, Database, Kind, MODIFYING, REBOOTING, STARTING, STOPPED,
    STOPPING,
};
use crate::protocol::Fault;

pub fn not_found(id: &str) -> Fault {
    Fault::new(
        404,
        "DBInstanceNotFound",
        format!("DBInstance {id} not found."),
    )
}

fn wrong_state(id: &str, wanted: &str) -> Fault {
    Fault::bad_request(
        "InvalidDBInstanceState",
        format!("Instance {id} is not in {wanted} state."),
    )
}

/// The instance named, or RDS's error.
pub fn found(ctx: &Ctx, id: &str) -> Result<Database, Fault> {
    core::database(ctx.store, &id.to_ascii_lowercase())
        .map_err(internal)?
        .ok_or_else(|| not_found(id))
}

/// An instance as replies have it, with its tags.
pub fn written(ctx: &Ctx, db: &Database) -> Result<String, Fault> {
    let tags = records::tags(ctx.store, &db.resource).map_err(Fault::internal)?;
    Ok(xml::instance(db, ctx.host, &tags))
}

fn reply(ctx: &Ctx, db: &Database) -> Result<String, Fault> {
    written(ctx, db)
}

/// Says why databases can't be made when no container engine answers.
async fn engine_ready(ctx: &Ctx<'_>) -> Result<(), Fault> {
    ctx.runner.engine.ping().await.map_err(|e| {
        Fault::bad_request(
            "ContainerEngineUnavailable",
            format!(
                "ferrocloud runs each database in a container, and no container engine answers at {} ({e}). \
                 Run ferrocloud where Docker (or another engine with Docker's API) runs, or give its container \
                 the engine's socket: -v /var/run/docker.sock:/var/run/docker.sock",
                ctx.runner.engine.address()
            ),
        )
    })
}

/// A password ferrocloud makes: letters and digits, as many as asked.
fn new_password(length: usize) -> String {
    crate::sts::random("", length)
}

/// Keeps a password in Secrets Manager, as `ManageMasterUserPassword`
/// asks; gives back the secret's ARN.
fn keep_password(
    ctx: &Ctx,
    db_resource_id: &str,
    user: &str,
    password: &str,
    arn: &str,
) -> Result<String, Fault> {
    crate::secretsmanager::keep_for_service(
        ctx.store,
        &ctx.region,
        &format!("rds!{db_resource_id}"),
        &format!("Secret associated with primary RDS DB instance: {arn}"),
        &json!({ "username": user, "password": password }).to_string(),
    )
    .map_err(Fault::internal)
}

/// The group named, which must be there; None when none is named.
fn group(ctx: &Ctx, kind: &str, field: &str) -> Result<Option<String>, Fault> {
    let Some(name) = ctx.params.get(field).filter(|n| !n.is_empty()) else {
        return Ok(None);
    };
    let name = name.to_ascii_lowercase();
    if kind == PARAMETER_GROUP && name.starts_with("default.") {
        return Ok(Some(name));
    }
    if records::group(ctx.store, kind, &name)
        .map_err(Fault::internal)?
        .is_none()
    {
        return Err(if kind == SUBNET_GROUP {
            Fault::new(
                404,
                "DBSubnetGroupNotFoundFault",
                format!("DBSubnetGroup {name} not found."),
            )
        } else {
            Fault::new(
                404,
                "DBParameterGroupNotFound",
                format!("DBParameterGroup not found: {name}"),
            )
        });
    }
    Ok(Some(name))
}

/// What's kept about an instance from a create's or restore's fields.
fn kept(ctx: &Ctx, kind: Kind, version: &str, from: &Value) -> Result<Value, Fault> {
    let p = &ctx.params;
    let text = |field: &str, key: &str, default: &str| -> Value {
        json!(
            p.get(field)
                .map(str::to_owned)
                .or_else(|| from[key].as_str().map(str::to_owned))
                .unwrap_or_else(|| default.to_owned())
        )
    };
    let flag = |field: &str, key: &str, default: bool| -> Value {
        json!(
            checks::flag(p.get(field))
                .or_else(|| from[key].as_bool())
                .unwrap_or(default)
        )
    };
    let number = |field: &str, key: &str, default: i64| -> Result<Value, Fault> {
        Ok(json!(
            checks::number(field, p.get(field))?
                .or_else(|| from[key].as_i64())
                .unwrap_or(default)
        ))
    };
    let subnet_group = group(ctx, SUBNET_GROUP, "DBSubnetGroupName")?;
    let subnet = match &subnet_group {
        Some(name) => records::group(ctx.store, SUBNET_GROUP, name)
            .map_err(Fault::internal)?
            .unwrap_or_default(),
        None => Value::Null,
    };
    let parameter_group = group(ctx, PARAMETER_GROUP, "DBParameterGroupName")?
        .unwrap_or_else(|| format!("default.{}", xml::family(kind, version)));
    let mut security_groups = p.named_values("VpcSecurityGroupIds", "VpcSecurityGroupId");
    if security_groups.is_empty() {
        security_groups = from["security_groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
    }
    Ok(json!({
        "region": ctx.region,
        "class": text("DBInstanceClass", "class", "db.t4g.micro"),
        "storage": number("AllocatedStorage", "storage", 20)?,
        "storage_type": text("StorageType", "storage_type", "gp2"),
        "multi_az": flag("MultiAZ", "multi_az", false),
        "backup_retention": number("BackupRetentionPeriod", "backup_retention", 1)?,
        "backup_window": text("PreferredBackupWindow", "backup_window", "03:00-03:30"),
        "maintenance_window": text("PreferredMaintenanceWindow", "maintenance_window", "sun:05:00-sun:05:30"),
        "parameter_group": parameter_group,
        "subnet_group": subnet_group,
        "subnet_group_description": subnet["description"],
        "vpc": subnet["vpc"],
        "security_groups": security_groups,
        "publicly_accessible": flag("PubliclyAccessible", "publicly_accessible", false),
        "deletion_protection": flag("DeletionProtection", "deletion_protection", false),
        "copy_tags": flag("CopyTagsToSnapshot", "copy_tags", false),
        "auto_minor": flag("AutoMinorVersionUpgrade", "auto_minor", true),
        "iops": number("Iops", "iops", 0)?,
        "max_storage": number("MaxAllocatedStorage", "max_storage", 0)?,
        "monitoring_interval": number("MonitoringInterval", "monitoring_interval", 0)?,
        "iam_auth": flag("EnableIAMDatabaseAuthentication", "iam_auth", false),
        "performance_insights": flag("EnablePerformanceInsights", "performance_insights", false),
        "encrypted": flag("StorageEncrypted", "encrypted", false),
        "kms_key": text("KmsKeyId", "kms_key", ""),
        "az": text("AvailabilityZone", "az", &format!("{}a", ctx.region)),
        "resource_id": format!("db-{}", crate::sts::random("", 26)),
    }))
}

pub async fn create(ctx: &Ctx<'_>) -> Result<String, Fault> {
    let p = &ctx.params;
    let id = checks::identifier("DBInstanceIdentifier", p.required("DBInstanceIdentifier")?)?;
    let kind = checks::engine(p.required("Engine")?)?;
    let (version, release) = checks::version(kind, p.get("EngineVersion"))?;
    let user = p.required("MasterUsername")?.to_owned();
    checks::user(kind, &user)?;
    let managed = checks::flag(p.get("ManageMasterUserPassword")) == Some(true);
    let password = match (managed, p.get("MasterUserPassword")) {
        (true, Some(_)) => {
            return Err(combination(
                "You can't specify MasterUserPassword when ManageMasterUserPassword is turned on.",
            ));
        }
        (true, None) => new_password(28),
        (false, _) => {
            let password = p.required("MasterUserPassword")?.to_owned();
            checks::password(kind, &password)?;
            password
        }
    };
    let database = p.get("DBName").filter(|n| !n.is_empty()).map(str::to_owned);
    if let Some(name) = &database {
        checks::database_name(kind, name)?;
    }
    let port = p.get("Port").map(checks::port).transpose()?;
    if core::database(ctx.store, &id).map_err(internal)?.is_some() {
        return Err(Fault::bad_request(
            "DBInstanceAlreadyExists",
            "DB instance already exists",
        ));
    }
    let mut details = kept(ctx, kind, &version, &Value::Null)?;
    // A version down to the minor one is reported as asked; only a major
    // one, as the server runs it.
    details["exact_version"] = json!(
        p.get("EngineVersion")
            .is_some_and(|v| !v.is_empty() && v != release.major)
    );
    engine_ready(ctx).await?;
    let resource = ctx.arn("db", &id);
    if managed {
        let resource_id = xml::text(&details, "resource_id").to_owned();
        details["secret_arn"] = json!(keep_password(
            ctx,
            &resource_id,
            &user,
            &password,
            &resource
        )?);
    }
    let db = Database {
        id: id.clone(),
        engine: kind.name().to_owned(),
        version,
        user,
        password,
        root_password: if kind == Kind::Postgres {
            String::new()
        } else {
            new_password(24)
        },
        database,
        port,
        host_port: None,
        status: CREATING.to_owned(),
        note: String::new(),
        created: crate::clock::now_millis(),
        from_snapshot: None,
        resource,
        pending: json!({}),
        details,
        stats: Value::Null,
    };
    core::insert_database(ctx.store, &db)
        .map_err(|_| Fault::bad_request("DBInstanceAlreadyExists", "DB instance already exists"))?;
    records::add_tags(ctx.store, &db.resource, &p.named_tags("Tags", "Tag"))
        .map_err(Fault::internal)?;
    reply(ctx, &db)
}

pub async fn restore(ctx: &Ctx<'_>) -> Result<String, Fault> {
    let p = &ctx.params;
    let id = checks::identifier("DBInstanceIdentifier", p.required("DBInstanceIdentifier")?)?;
    let snap = snapshots::found(ctx, p.required("DBSnapshotIdentifier")?)?;
    if snap.status != AVAILABLE {
        return Err(Fault::bad_request(
            "InvalidDBSnapshotState",
            format!("Snapshot {} is not in available state.", snap.id),
        ));
    }
    let kind = Kind::of(&snap.engine).unwrap_or(Kind::Postgres);
    if let Some(engine) = p.get("Engine")
        && engine != snap.engine
    {
        return Err(combination(format!(
            "The engine of the snapshot is {} and can't be restored as {engine}.",
            snap.engine
        )));
    }
    let port = p.get("Port").map(checks::port).transpose()?;
    if core::database(ctx.store, &id).map_err(internal)?.is_some() {
        return Err(Fault::bad_request(
            "DBInstanceAlreadyExists",
            "DB instance already exists",
        ));
    }
    let mut details = kept(ctx, kind, &snap.version, &snap.details)?;
    details["exact_version"] = json!(true);
    engine_ready(ctx).await?;
    let db = Database {
        id: id.clone(),
        engine: snap.engine.clone(),
        version: snap.version.clone(),
        user: snap.user.clone(),
        password: snap.password.clone(),
        root_password: snap.root_password.clone(),
        database: snap.database_name.clone(),
        port: port.or(snap.port),
        host_port: None,
        status: CREATING.to_owned(),
        note: String::new(),
        created: crate::clock::now_millis(),
        from_snapshot: Some(snap.id.clone()),
        resource: ctx.arn("db", &id),
        pending: json!({}),
        details,
        stats: Value::Null,
    };
    core::insert_database(ctx.store, &db)
        .map_err(|_| Fault::bad_request("DBInstanceAlreadyExists", "DB instance already exists"))?;
    records::add_tags(ctx.store, &db.resource, &p.named_tags("Tags", "Tag"))
        .map_err(Fault::internal)?;
    reply(ctx, &db)
}

pub fn describe(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let mut found: Vec<Database> = match p.get("DBInstanceIdentifier").filter(|i| !i.is_empty()) {
        Some(id) => {
            let id = id.rsplit(':').next().unwrap_or(id);
            vec![self::found(ctx, id)?]
        }
        None => core::databases(ctx.store).map_err(internal)?,
    };
    for filter in p.items("Filters", "Filter") {
        let name = filter
            .iter()
            .find(|(k, _)| *k == "Name")
            .map(|(_, v)| *v)
            .unwrap_or_default();
        let values: Vec<&str> = filter
            .iter()
            .filter(|(k, _)| k.starts_with("Values."))
            .map(|(_, v)| *v)
            .collect();
        found.retain(|db| match name {
            "db-instance-id" => values.iter().any(|v| *v == db.id || *v == db.resource),
            "engine" => values.contains(&db.engine.as_str()),
            "dbi-resource-id" => values.contains(&xml::text(&db.details, "resource_id")),
            _ => true,
        });
    }
    let items: Result<String, Fault> = found.iter().map(|db| reply(ctx, db)).collect();
    Ok(format!("<DBInstances>{}</DBInstances>", items?))
}

pub fn modify(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let id = p.required("DBInstanceIdentifier")?;
    let db = found(ctx, id)?;
    if db.status != AVAILABLE {
        return Err(wrong_state(&db.id, "available"));
    }
    let kind = Kind::of(&db.engine).unwrap_or(Kind::Postgres);
    if p.get("NewDBInstanceIdentifier")
        .is_some_and(|n| !n.eq_ignore_ascii_case(&db.id))
    {
        return Err(combination("ferrocloud can't rename DB instances yet."));
    }
    let version = match p.get("EngineVersion") {
        Some(asked) => {
            let (version, release) = checks::version(kind, Some(asked))?;
            if release != kind.release_of(&db.version) {
                return Err(combination(format!(
                    "ferrocloud can't upgrade a DB instance to another major version yet: {} to {version}.",
                    db.version
                )));
            }
            Some(version)
        }
        None => None,
    };
    let mut password = p.get("MasterUserPassword").map(str::to_owned);
    if let Some(password) = &password {
        checks::password(kind, password)?;
    }
    let mut secret = None;
    let managed = checks::flag(p.get("ManageMasterUserPassword"));
    let rotate = checks::flag(p.get("RotateMasterUserPassword")) == Some(true);
    if managed == Some(true) || (rotate && !xml::text(&db.details, "secret_arn").is_empty()) {
        if password.is_some() {
            return Err(combination(
                "You can't specify MasterUserPassword when ManageMasterUserPassword is turned on.",
            ));
        }
        let new = new_password(28);
        secret = Some(keep_password(
            ctx,
            xml::text(&db.details, "resource_id"),
            &db.user,
            &new,
            &db.resource,
        )?);
        password = Some(new);
    }
    let port = p.get("DBPortNumber").map(checks::port).transpose()?;
    let parameter_group = group(ctx, PARAMETER_GROUP, "DBParameterGroupName")?;
    let security_groups = p.named_values("VpcSecurityGroupIds", "VpcSecurityGroupId");
    let mut numbers = Vec::new();
    for (field, key) in [
        ("AllocatedStorage", "storage"),
        ("BackupRetentionPeriod", "backup_retention"),
        ("Iops", "iops"),
        ("MaxAllocatedStorage", "max_storage"),
        ("MonitoringInterval", "monitoring_interval"),
    ] {
        if let Some(n) = checks::number(field, p.get(field))? {
            numbers.push((key, n));
        }
    }
    let mut moved = false;
    let changed = core::change_database(ctx.store, &db.id, |d| {
        if d.status != AVAILABLE {
            return false;
        }
        moved = true;
        let details = &mut d.details;
        for (field, key) in [
            ("DBInstanceClass", "class"),
            ("StorageType", "storage_type"),
            ("PreferredBackupWindow", "backup_window"),
            ("PreferredMaintenanceWindow", "maintenance_window"),
        ] {
            if let Some(text) = p.get(field) {
                details[key] = json!(text);
            }
        }
        for (field, key) in [
            ("MultiAZ", "multi_az"),
            ("PubliclyAccessible", "publicly_accessible"),
            ("DeletionProtection", "deletion_protection"),
            ("CopyTagsToSnapshot", "copy_tags"),
            ("AutoMinorVersionUpgrade", "auto_minor"),
            ("EnableIAMDatabaseAuthentication", "iam_auth"),
            ("EnablePerformanceInsights", "performance_insights"),
        ] {
            if let Some(flag) = checks::flag(p.get(field)) {
                details[key] = json!(flag);
            }
        }
        for (key, n) in &numbers {
            details[*key] = json!(n);
        }
        if let Some(group) = &parameter_group {
            details["parameter_group"] = json!(group);
        }
        if !security_groups.is_empty() {
            details["security_groups"] = json!(security_groups);
        }
        if let Some(arn) = &secret {
            details["secret_arn"] = json!(arn);
        } else if managed == Some(false) {
            details["secret_arn"] = Value::Null;
        }
        if let Some(version) = &version {
            d.version = version.clone();
        }
        if !d.pending.is_object() {
            d.pending = json!({});
        }
        if let Some(password) = &password {
            d.pending["password"] = json!(password);
        }
        if let Some(port) = port
            && Some(port) != d.host_port
        {
            d.port = Some(port);
            d.pending["recreate"] = json!(true);
        }
        if password.is_some() || d.pending["recreate"].as_bool() == Some(true) {
            d.status = MODIFYING.to_owned();
        }
        true
    })
    .map_err(internal)?
    .ok_or_else(|| not_found(id))?;
    if !moved {
        return Err(wrong_state(&db.id, "available"));
    }
    reply(ctx, &changed)
}

pub fn delete(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let db = found(ctx, p.required("DBInstanceIdentifier")?)?;
    if db.status == DELETING {
        return Err(Fault::bad_request(
            "InvalidDBInstanceState",
            format!("Instance {} is already being deleted.", db.id),
        ));
    }
    if db.details["deletion_protection"].as_bool() == Some(true) {
        return Err(combination(
            "Cannot delete protected DB Instance, please disable deletion protection and try again.",
        ));
    }
    let skip = checks::flag(p.get("SkipFinalSnapshot")).unwrap_or(false);
    let last = p.get("FinalDBSnapshotIdentifier").filter(|s| !s.is_empty());
    let last = match (skip, last) {
        (false, None) => {
            return Err(combination(
                "FinalDBSnapshotIdentifier is required unless SkipFinalSnapshot is specified.",
            ));
        }
        (true, Some(_)) => {
            return Err(combination(
                "FinalDBSnapshotIdentifier can't be specified when SkipFinalSnapshot is enabled.",
            ));
        }
        (_, last) => last,
    };
    let mut pending = db.pending.clone();
    if !pending.is_object() {
        pending = json!({});
    }
    if let Some(last) = last {
        let snap = snapshots::make(ctx, &db, last, &[])?;
        pending["final_snapshot"] = json!(snap.id);
    }
    let changed = core::change_database(ctx.store, &db.id, |d| {
        d.status = DELETING.to_owned();
        d.note = String::new();
        d.pending = pending;
        true
    })
    .map_err(internal)?
    .ok_or_else(|| not_found(&db.id))?;
    let xml = reply(ctx, &changed)?;
    records::forget(ctx.store, &db.resource).map_err(Fault::internal)?;
    Ok(xml)
}

/// Moves an instance on from the status it must be in.
fn move_on(ctx: &Ctx, from: &str, to: &str) -> Result<String, Fault> {
    let db = found(ctx, ctx.params.required("DBInstanceIdentifier")?)?;
    if !core::move_database(ctx.store, &db.id, &[from], to, "").map_err(internal)? {
        return Err(wrong_state(&db.id, from));
    }
    reply(ctx, &found(ctx, &db.id)?)
}

pub fn stop(ctx: &Ctx) -> Result<String, Fault> {
    move_on(ctx, AVAILABLE, STOPPING)
}

pub async fn start(ctx: &Ctx<'_>) -> Result<String, Fault> {
    let db = found(ctx, ctx.params.required("DBInstanceIdentifier")?)?;
    if db.status != STOPPED {
        return Err(wrong_state(&db.id, STOPPED));
    }
    engine_ready(ctx).await?;
    move_on(ctx, STOPPED, STARTING)
}

pub fn reboot(ctx: &Ctx) -> Result<String, Fault> {
    move_on(ctx, AVAILABLE, REBOOTING)
}

/// Automated backups: none are taken.
pub fn automated_backups(ctx: &Ctx) -> Result<String, Fault> {
    if let Some(id) = ctx
        .params
        .get("DBInstanceIdentifier")
        .filter(|i| !i.is_empty())
        && core::database(ctx.store, &id.to_ascii_lowercase())
            .map_err(internal)?
            .is_none()
    {
        return Err(Fault::new(
            404,
            "DBInstanceAutomatedBackupNotFound",
            format!("No automated backup found for {id}"),
        ));
    }
    Ok("<DBInstanceAutomatedBackups/>".to_owned())
}
