//! RDS: real PostgreSQL, MySQL and MariaDB servers, over the databases
//! core in [`crate::databases`]. The query protocol.
//!
//! What's real: each DB instance is a server of the engine and version
//! asked for, in a container, with its master user, password and first
//! database, reachable at its endpoint; stopping, starting, rebooting,
//! changing the password or port, deleting (with a last snapshot), and
//! snapshots as copies of its data that new instances start from. The
//! password can be kept in Secrets Manager. Kept, not real: the instance
//! class, storage size and type, Multi-AZ, backups' settings, subnet and
//! parameter groups, security groups.
//!
//! - `instances.rs`: creating, describing, changing, stopping, starting,
//!   rebooting, deleting and restoring DB instances.
//! - `snapshots.rs`: DB snapshots.
//! - `groups.rs`: subnet groups and parameter groups, kept.
//! - `tags.rs`: tags on any of them.
//! - `versions.rs`: `DescribeDBEngineVersions`.
//! - `logs.rs`: the server's log, read from its container.
//! - `checks.rs`: what names, users and passwords may be.
//! - `xml.rs`: how they're written in replies.
//! - `records.rs`: groups and tags, in SQLite.
//! - `inventory.rs`: what it holds, for the web console, and its metrics.

mod checks;
mod groups;
mod instances;
mod inventory;
mod logs;
mod records;
mod snapshots;
mod tags;
mod versions;
mod xml;

use std::sync::Arc;

use crate::ACCOUNT;
use crate::databases::{self, Runner};
use crate::engine::Engine;
use crate::metrics::Datum;
use crate::protocol::Fault;
use crate::query::{self, Params};
use crate::service::{Call, Handled, Listing, Service, Worker};
use crate::store::Store;

const NAMESPACE: &str = "http://rds.amazonaws.com/doc/2014-10-31/";

pub struct Rds {
    runner: Arc<Runner>,
    /// The address endpoints give: `localhost`, unless set otherwise.
    host: String,
}

impl Default for Rds {
    /// With the engine `DOCKER_HOST` names (or the usual one), images from
    /// `FERROCLOUD_IMAGE_REGISTRY`, and endpoints at
    /// `FERROCLOUD_DATABASE_HOST` (`localhost`).
    fn default() -> Self {
        let registry = std::env::var("FERROCLOUD_IMAGE_REGISTRY").unwrap_or_default();
        let host = std::env::var("FERROCLOUD_DATABASE_HOST")
            .ok()
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "localhost".to_owned());
        Self::new(Engine::from_env(), registry, host)
    }
}

impl Rds {
    /// With images from `registry` (Docker Hub when empty), and endpoints
    /// at `host`.
    pub fn new(engine: Engine, registry: String, host: String) -> Self {
        Self {
            runner: Arc::new(Runner::new(engine, registry, "rds")),
            host,
        }
    }
}

/// What every operation needs.
pub struct Ctx<'a> {
    store: &'a Store,
    runner: &'a Runner,
    host: &'a str,
    region: String,
    params: Params,
}

impl Ctx<'_> {
    fn arn(&self, kind: &str, name: &str) -> String {
        arn(&self.region, kind, name)
    }
}

/// `arn:aws:rds:<region>:<account>:<kind>:<name>`; kinds `db`, `snapshot`,
/// `subgrp`, `pg`.
fn arn(region: &str, kind: &str, name: &str) -> String {
    format!("arn:aws:rds:{region}:{ACCOUNT}:{kind}:{name}")
}

/// The core's problems, worded as RDS does.
fn internal(e: databases::Problem) -> Fault {
    Fault::internal(format!("{e:?}"))
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterValue", message)
}

fn combination(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterCombination", message)
}

impl Service for Rds {
    fn name(&self) -> &'static str {
        "rds"
    }

    fn title(&self) -> &'static str {
        "RDS"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["rds"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        databases::records::init(store)?;
        records::init(store)?;
        // After a reset: what's left of the old ones goes.
        self.runner.check_soon();
        Ok(())
    }

    fn run(&self, store: Arc<Store>) -> Option<Worker> {
        Some(Box::pin(self.runner.clone().run(store)))
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store, &self.host)
    }

    fn gauges(&self, store: &Store, now: u64) -> Vec<Datum> {
        inventory::gauges(store, now)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            let action = call.route.operation.clone().unwrap_or_default();
            let ctx = Ctx {
                store,
                runner: &self.runner,
                host: &self.host,
                region: call.route.region.clone(),
                params: Params::of(&call),
            };
            let result = run(&action, &ctx).await?;
            self.runner.wake();
            Ok(match result {
                Some(result) => query::reply(&action, NAMESPACE, &result, &call.request_id),
                None => query::empty_reply(&action, NAMESPACE, &call.request_id),
            })
        })
    }
}

const OPERATIONS: &[&str] = &[
    "AddTagsToResource",
    "CreateDBInstance",
    "CreateDBParameterGroup",
    "CreateDBSnapshot",
    "CreateDBSubnetGroup",
    "DeleteDBInstance",
    "DeleteDBParameterGroup",
    "DeleteDBSnapshot",
    "DeleteDBSubnetGroup",
    "DescribeDBEngineVersions",
    "DescribeDBInstanceAutomatedBackups",
    "DescribeDBInstances",
    "DescribeDBLogFiles",
    "DescribeDBParameterGroups",
    "DescribeDBParameters",
    "DescribeDBSnapshots",
    "DescribeDBSubnetGroups",
    "DownloadDBLogFilePortion",
    "ListTagsForResource",
    "ModifyDBInstance",
    "ModifyDBParameterGroup",
    "ModifyDBSubnetGroup",
    "RebootDBInstance",
    "RemoveTagsFromResource",
    "RestoreDBInstanceFromDBSnapshot",
    "StartDBInstance",
    "StopDBInstance",
];

/// Runs an operation: XML for its result element, or None for one that
/// returns nothing.
async fn run(action: &str, ctx: &Ctx<'_>) -> Result<Option<String>, Fault> {
    let result = match action {
        "CreateDBInstance" => instances::create(ctx).await?,
        "RestoreDBInstanceFromDBSnapshot" => instances::restore(ctx).await?,
        "DescribeDBInstances" => instances::describe(ctx)?,
        "ModifyDBInstance" => instances::modify(ctx)?,
        "DeleteDBInstance" => instances::delete(ctx)?,
        "StopDBInstance" => instances::stop(ctx)?,
        "StartDBInstance" => instances::start(ctx).await?,
        "RebootDBInstance" => instances::reboot(ctx)?,
        "DescribeDBInstanceAutomatedBackups" => instances::automated_backups(ctx)?,
        "CreateDBSnapshot" => snapshots::create(ctx)?,
        "DescribeDBSnapshots" => snapshots::describe(ctx)?,
        "DeleteDBSnapshot" => snapshots::delete(ctx)?,
        "CreateDBSubnetGroup" => groups::create_subnet_group(ctx)?,
        "DescribeDBSubnetGroups" => groups::describe_subnet_groups(ctx)?,
        "ModifyDBSubnetGroup" => groups::modify_subnet_group(ctx)?,
        "DeleteDBSubnetGroup" => return groups::delete_subnet_group(ctx).map(|()| None),
        "CreateDBParameterGroup" => groups::create_parameter_group(ctx)?,
        "DescribeDBParameterGroups" => groups::describe_parameter_groups(ctx)?,
        "ModifyDBParameterGroup" => groups::modify_parameter_group(ctx)?,
        "DescribeDBParameters" => groups::describe_parameters(ctx)?,
        "DeleteDBParameterGroup" => return groups::delete_parameter_group(ctx).map(|()| None),
        "AddTagsToResource" => return tags::add(ctx).map(|()| None),
        "RemoveTagsFromResource" => return tags::remove(ctx).map(|()| None),
        "ListTagsForResource" => tags::list(ctx)?,
        "DescribeDBEngineVersions" => versions::describe(ctx)?,
        "DescribeDBLogFiles" => logs::describe(ctx).await?,
        "DownloadDBLogFilePortion" => logs::download(ctx).await?,
        other => {
            return Err(Fault::bad_request(
                "InvalidAction",
                format!("ferrocloud doesn't support RDS's {other} yet"),
            ));
        }
    };
    Ok(Some(result))
}
