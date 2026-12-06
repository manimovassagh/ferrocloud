//! DynamoDB: tables of items over the tables core in [`crate::tables`].
//! JSON 1.0.
//!
//! What's real: items and their keys, conditions, updates, projections,
//! queries and scans with paging, secondary indexes (global and local),
//! batches, transactions that all happen or none do, expiry (TTL), tags.
//! Kept but not enforced: capacity and billing settings, streams,
//! encryption, point-in-time recovery, deletion protection's own
//! settings beyond refusing the delete.
//!
//! - `input.rs`: reading items, keys and expressions from a request.
//! - `tables.rs`: creating, describing, listing, updating and deleting
//!   tables; expiry, backups settings, tags and limits.
//! - `items.rs`: putting, getting, updating and deleting one item, and
//!   the plan of a write that batches and transactions share.
//! - `reads.rs`: queries and scans.
//! - `many.rs`: batches and transactions.
//! - `legacy.rs`: the older condition and update parameters (`Expected`,
//!   `KeyConditions`, `AttributeUpdates`…) turned into expressions.
//! - `inventory.rs`: tables and their items as the web console shows them.

mod input;
mod inventory;
mod items;
mod legacy;
mod many;
mod reads;
mod tables;

use std::cell::RefCell;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::json_input::Input;
use crate::metrics::Datum;
use crate::protocol::{Fault, Protocol, Reply};
use crate::service::{Call, Handled, Listing, Service};
use crate::store::Store;
use crate::tables::records::{self, Problem, Schema};
use crate::{ACCOUNT, clock};

pub struct DynamoDb;

/// What every operation needs.
pub struct Ctx<'a> {
    db: &'a Connection,
    now: u64,
    region: String,
    /// CloudWatch numbers to write once the database is free again.
    metrics: RefCell<Vec<Datum>>,
}

impl Ctx<'_> {
    /// Adds to one of a table's numbers, as `AWS/DynamoDB` has them.
    fn count(&self, metric: &str, table: &str, operation: Option<&str>, value: f64) {
        let mut dimensions = vec![("TableName", table)];
        if let Some(operation) = operation {
            dimensions.push(("Operation", operation));
        }
        self.metrics.borrow_mut().push(Datum::value(
            "AWS/DynamoDB",
            metric,
            &dimensions,
            "Count",
            self.now / 1000,
            value,
        ));
    }

    fn table_arn(&self, name: &str) -> String {
        format!("arn:aws:dynamodb:{}:{ACCOUNT}:table/{name}", self.region)
    }

    /// A table's schema, after sweeping its expired items.
    fn table(&self, name: &str) -> Result<Schema, Fault> {
        let (schema, _) = records::load(self.db, name).map_err(fault)?;
        if schema.expiry.is_some() {
            records::sweep(self.db, name, self.now / 1000).map_err(fault)?;
        }
        Ok(schema)
    }
}

/// The core's problems, worded as DynamoDB does.
fn fault(problem: Problem) -> Fault {
    match problem {
        Problem::NoTable(name) => Fault::bad_request(
            "ResourceNotFoundException",
            format!("Requested resource not found: Table: {name} not found"),
        ),
        Problem::Exists(name) => Fault::bad_request(
            "ResourceInUseException",
            format!("Table already exists: {name}"),
        ),
        Problem::Invalid(message) => invalid(message),
        Problem::Internal(e) => Fault::internal(e),
    }
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("ValidationException", message)
}

/// `TableName`, which most operations need.
fn table_name(input: &Input) -> Result<&str, Fault> {
    let name = input.required("TableName", "ValidationException")?;
    if !(1..=1024).contains(&name.len()) {
        return Err(invalid(
            "TableName must be at least 1 characters long and at most 1024 characters long",
        ));
    }
    Ok(name)
}

/// What `ReturnConsumedCapacity` asks to be told, for `units` of a table.
fn capacity(input: &Input, table: &str, units: f64) -> Option<Value> {
    match input.text("ReturnConsumedCapacity") {
        Some("TOTAL") => Some(json!({ "TableName": table, "CapacityUnits": units })),
        Some("INDEXES") => Some(json!({
            "TableName": table,
            "CapacityUnits": units,
            "Table": { "CapacityUnits": units },
        })),
        _ => None,
    }
}

fn run(operation: &str, ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    match operation {
        "CreateTable" => tables::create(ctx, input),
        "DescribeTable" => tables::describe(ctx, input),
        "ListTables" => tables::list(ctx, input),
        "UpdateTable" => tables::update(ctx, input),
        "DeleteTable" => tables::delete(ctx, input),
        "UpdateTimeToLive" => tables::update_ttl(ctx, input),
        "DescribeTimeToLive" => tables::describe_ttl(ctx, input),
        "DescribeContinuousBackups" => tables::describe_backups(ctx, input),
        "UpdateContinuousBackups" => tables::update_backups(ctx, input),
        "TagResource" => tables::tag(ctx, input),
        "UntagResource" => tables::untag(ctx, input),
        "ListTagsOfResource" => tables::list_tags(ctx, input),
        "DescribeLimits" => Ok(json!({
            "AccountMaxReadCapacityUnits": 80000,
            "AccountMaxWriteCapacityUnits": 80000,
            "TableMaxReadCapacityUnits": 40000,
            "TableMaxWriteCapacityUnits": 40000,
        })),
        "DescribeKinesisStreamingDestination" => {
            let name = table_name(input)?;
            ctx.table(name)?;
            Ok(json!({ "TableName": name, "KinesisDataStreamDestinations": [] }))
        }
        "PutItem" => items::put(ctx, input),
        "GetItem" => items::get(ctx, input),
        "UpdateItem" => items::update(ctx, input),
        "DeleteItem" => items::delete(ctx, input),
        "Query" => reads::query(ctx, input),
        "Scan" => reads::scan(ctx, input),
        "BatchGetItem" => many::batch_get(ctx, input),
        "BatchWriteItem" => many::batch_write(ctx, input),
        "TransactGetItems" => many::transact_get(ctx, input),
        "TransactWriteItems" => many::transact_write(ctx, input),
        other => Err(Fault::bad_request(
            "UnknownOperationException",
            format!(
                "ferrocloud's DynamoDB doesn't support {other} yet. What it does: /_ferrocloud/services"
            ),
        )),
    }
}

/// Runs one request in one transaction: a write that fails changes
/// nothing.
fn respond(call: &Call, store: &Store) -> Result<Value, Fault> {
    let input = Input::of(call)?;
    let (result, metrics) = {
        let db = store.db();
        let tx = db
            .unchecked_transaction()
            .map_err(|e| Fault::internal(e.to_string()))?;
        let ctx = Ctx {
            db: &tx,
            now: clock::now_millis(),
            region: call.route.region.clone(),
            metrics: RefCell::default(),
        };
        let operation = call.route.operation.as_deref().unwrap_or_default();
        let result = run(operation, &ctx, &input);
        let metrics = ctx.metrics.take();
        drop(ctx);
        if result.is_ok() {
            tx.commit().map_err(|e| Fault::internal(e.to_string()))?;
        }
        (result, metrics)
    };
    // Metrics are kept only when CloudWatch is there to set them up.
    let _ = crate::metrics::records::record(store, &metrics);
    result
}

impl Service for DynamoDb {
    fn name(&self) -> &'static str {
        "dynamodb"
    }

    fn title(&self) -> &'static str {
        "DynamoDB"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["dynamodb"]
    }

    fn target_prefixes(&self) -> &'static [&'static str] {
        &["DynamoDB_20120810"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        records::init(store)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            let result = respond(&call, store)?;
            Ok(Reply::ok(Protocol::Json10, result.to_string()))
        })
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store)
    }

    fn browse(&self, store: &Store, path: &str) -> Result<Value, String> {
        inventory::browse(store, path)
    }
}

const OPERATIONS: &[&str] = &[
    "BatchGetItem",
    "BatchWriteItem",
    "CreateTable",
    "DeleteItem",
    "DeleteTable",
    "DescribeContinuousBackups",
    "DescribeKinesisStreamingDestination",
    "DescribeLimits",
    "DescribeTable",
    "DescribeTimeToLive",
    "GetItem",
    "ListTables",
    "ListTagsOfResource",
    "PutItem",
    "Query",
    "Scan",
    "TagResource",
    "TransactGetItems",
    "TransactWriteItems",
    "UntagResource",
    "UpdateContinuousBackups",
    "UpdateItem",
    "UpdateTable",
    "UpdateTimeToLive",
];
