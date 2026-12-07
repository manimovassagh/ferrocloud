//! DB instances and snapshots written as RDS's replies have them.

use serde_json::Value;

use crate::clock;
use crate::databases::{Database, Kind, Snapshot};
use crate::query::element;

/// A detail kept as text, or empty.
pub fn text<'a>(details: &'a Value, key: &str) -> &'a str {
    details[key].as_str().unwrap_or_default()
}

fn flag(details: &Value, key: &str) -> bool {
    details[key].as_bool().unwrap_or(false)
}

fn number(details: &Value, key: &str) -> i64 {
    details[key].as_i64().unwrap_or_default()
}

/// `<Name>text</Name>`, or nothing when the text is empty.
fn some(name: &str, text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        element(name, text)
    }
}

fn boolean(name: &str, value: bool) -> String {
    element(name, if value { "true" } else { "false" })
}

pub fn tag_list(tags: &[(String, String)]) -> String {
    let items: String = tags
        .iter()
        .map(|(k, v)| format!("<Tag>{}{}</Tag>", element("Key", k), element("Value", v)))
        .collect();
    format!("<TagList>{items}</TagList>")
}

/// The parameter group family of an engine's version: `postgres17`.
pub fn family(kind: Kind, version: &str) -> String {
    format!("{}{}", kind.name(), kind.release_of(version).major)
}

/// A DB instance.
pub fn instance(db: &Database, host: &str, tags: &[(String, String)]) -> String {
    let d = &db.details;
    let kind = Kind::of(&db.engine).unwrap_or(Kind::Postgres);
    let port = db.port.unwrap_or_else(|| kind.port());
    let mut x = String::from("<DBInstance>");
    x += &element("DBInstanceIdentifier", &db.id);
    x += &element("DBInstanceClass", text(d, "class"));
    x += &element("Engine", &db.engine);
    x += &element("DBInstanceStatus", &db.status);
    x += &element("MasterUsername", &db.user);
    if let Some(name) = &db.database {
        x += &element("DBName", name);
    }
    if let Some(published) = db.host_port {
        x += &format!(
            "<Endpoint>{}{}{}</Endpoint>",
            element("Address", host),
            element("Port", &published.to_string()),
            element("HostedZoneId", "Z2R2ITUGPM61AM")
        );
    }
    x += &element("AllocatedStorage", &number(d, "storage").to_string());
    x += &element("InstanceCreateTime", &clock::iso8601_millis(db.created));
    x += &some("PreferredBackupWindow", text(d, "backup_window"));
    x += &element(
        "BackupRetentionPeriod",
        &number(d, "backup_retention").to_string(),
    );
    x += "<DBSecurityGroups/>";
    let groups: String = d["security_groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|g| {
            format!(
                "<VpcSecurityGroupMembership>{}{}</VpcSecurityGroupMembership>",
                element("VpcSecurityGroupId", g),
                element("Status", "active")
            )
        })
        .collect();
    x += &format!("<VpcSecurityGroups>{groups}</VpcSecurityGroups>");
    x += &format!(
        "<DBParameterGroups><DBParameterGroup>{}{}</DBParameterGroup></DBParameterGroups>",
        element("DBParameterGroupName", text(d, "parameter_group")),
        element("ParameterApplyStatus", "in-sync")
    );
    x += &some("AvailabilityZone", text(d, "az"));
    let subnet = text(d, "subnet_group");
    if !subnet.is_empty() {
        x += &format!(
            "<DBSubnetGroup>{}{}{}{}<Subnets/></DBSubnetGroup>",
            element("DBSubnetGroupName", subnet),
            element(
                "DBSubnetGroupDescription",
                text(d, "subnet_group_description")
            ),
            element("VpcId", text(d, "vpc")),
            element("SubnetGroupStatus", "Complete")
        );
    }
    x += &some("PreferredMaintenanceWindow", text(d, "maintenance_window"));
    let mut pending = String::new();
    if let Some(password) = db.pending["password"].as_str()
        && !password.is_empty()
    {
        pending += &element("MasterUserPassword", "****");
    }
    x += &format!("<PendingModifiedValues>{pending}</PendingModifiedValues>");
    x += &boolean("MultiAZ", flag(d, "multi_az"));
    x += &element("EngineVersion", &db.version);
    x += &boolean("AutoMinorVersionUpgrade", flag(d, "auto_minor"));
    x += "<ReadReplicaDBInstanceIdentifiers/>";
    x += &element(
        "LicenseModel",
        if kind == Kind::Postgres {
            "postgresql-license"
        } else {
            "general-public-license"
        },
    );
    if number(d, "iops") > 0 {
        x += &element("Iops", &number(d, "iops").to_string());
    }
    x += &format!(
        "<OptionGroupMemberships><OptionGroupMembership>{}{}</OptionGroupMembership></OptionGroupMemberships>",
        element(
            "OptionGroupName",
            &format!(
                "default:{}-{}",
                kind.name(),
                kind.release_of(&db.version).major.replace('.', "-")
            )
        ),
        element("Status", "in-sync")
    );
    x += &boolean("PubliclyAccessible", flag(d, "publicly_accessible"));
    x += &element("StorageType", text(d, "storage_type"));
    x += &element("DbInstancePort", &port.to_string());
    x += &boolean("StorageEncrypted", flag(d, "encrypted"));
    x += &some("KmsKeyId", text(d, "kms_key"));
    x += &element("DbiResourceId", text(d, "resource_id"));
    x += &element("CACertificateIdentifier", "rds-ca-rsa2048-g1");
    x += &boolean("CopyTagsToSnapshot", flag(d, "copy_tags"));
    x += &element(
        "MonitoringInterval",
        &number(d, "monitoring_interval").to_string(),
    );
    x += &element("DBInstanceArn", &db.resource);
    x += &boolean("IAMDatabaseAuthenticationEnabled", flag(d, "iam_auth"));
    x += &boolean(
        "PerformanceInsightsEnabled",
        flag(d, "performance_insights"),
    );
    x += &boolean("DeletionProtection", flag(d, "deletion_protection"));
    if number(d, "max_storage") > 0 {
        x += &element("MaxAllocatedStorage", &number(d, "max_storage").to_string());
    }
    x += &tag_list(tags);
    let secret = text(d, "secret_arn");
    if !secret.is_empty() {
        x += &format!(
            "<MasterUserSecret>{}{}</MasterUserSecret>",
            element("SecretArn", secret),
            element("SecretStatus", "active")
        );
    }
    x += &element("NetworkType", "IPV4");
    x += &element("BackupTarget", "region");
    x += &boolean("CustomerOwnedIpEnabled", false);
    x += &boolean("DedicatedLogVolume", false);
    x += "</DBInstance>";
    x
}

/// A DB snapshot.
pub fn snapshot(snap: &Snapshot, tags: &[(String, String)]) -> String {
    let d = &snap.details;
    let kind = Kind::of(&snap.engine).unwrap_or(Kind::Postgres);
    let mut x = String::from("<DBSnapshot>");
    x += &element("DBSnapshotIdentifier", &snap.id);
    x += &element("DBInstanceIdentifier", &snap.database);
    x += &element("SnapshotCreateTime", &clock::iso8601_millis(snap.created));
    x += &element("Engine", &snap.engine);
    x += &element("AllocatedStorage", &number(d, "storage").to_string());
    x += &element("Status", &snap.status);
    x += &element(
        "Port",
        &snap.port.unwrap_or_else(|| kind.port()).to_string(),
    );
    x += &some("AvailabilityZone", text(d, "az"));
    x += &element(
        "InstanceCreateTime",
        &clock::iso8601_millis(number(d, "instance_created") as u64),
    );
    x += &element("MasterUsername", &snap.user);
    x += &element("EngineVersion", &snap.version);
    x += &element("SnapshotType", "manual");
    x += &element("PercentProgress", &snap.progress.to_string());
    x += &element("StorageType", text(d, "storage_type"));
    x += &boolean("Encrypted", flag(d, "encrypted"));
    x += &element("DBSnapshotArn", &snap.resource);
    x += &boolean("IAMDatabaseAuthenticationEnabled", false);
    x += &element("DbiResourceId", text(d, "resource_id"));
    x += &tag_list(tags);
    x += &element(
        "OriginalSnapshotCreateTime",
        &clock::iso8601_millis(snap.created),
    );
    x += &element("SnapshotTarget", "region");
    x += "</DBSnapshot>";
    x
}
