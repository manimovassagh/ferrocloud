//! CloudWatch Logs over the lines core in [`crate::journal`]. JSON 1.1
//! (and RPC v2 CBOR, for SDKs that call it so).
//!
//! What's real: groups and streams, putting lines and reading them back,
//! searching with filter patterns (what `aws logs tail` does), Logs
//! Insights queries, metric filters counting into CloudWatch, keeping
//! lines only as long as a group says, tags. Kept but not real:
//! encryption keys, a group's class, subscription filters (they come with
//! Kinesis and Lambda's triggers).
//!
//! - `groups.rs`: log groups, how long they keep lines, keys and tags.
//! - `events.rs`: streams, and putting, reading and searching lines.
//! - `queries.rs`: Logs Insights queries, and metric filters.
//! - `inventory.rs`: groups and their lines as the web console shows them.

mod events;
mod groups;
mod inventory;
mod queries;

use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::ACCOUNT;
use crate::journal::records::Problem;
use crate::json_input::Input;
use crate::protocol::{Fault, Protocol, Reply};
use crate::service::{Call, Handled, Listing, Service};
use crate::store::Store;

pub struct Logs;

/// What every operation needs.
pub struct Ctx<'a> {
    db: &'a Connection,
    /// Milliseconds since 1970.
    now: u64,
    region: String,
    /// CloudWatch numbers metric filters made, written once the database
    /// is free again.
    metrics: std::cell::RefCell<Vec<crate::metrics::Datum>>,
}

impl Ctx<'_> {
    /// A group's ARN, as `DescribeLogGroups` gives it (`…:*`) or as tags
    /// take it (without).
    fn group_arn(&self, name: &str) -> String {
        format!("arn:aws:logs:{}:{ACCOUNT}:log-group:{name}", self.region)
    }

    fn stream_arn(&self, group: &str, stream: &str) -> String {
        format!("{}:log-stream:{stream}", self.group_arn(group))
    }
}

/// The core's problems, worded as CloudWatch Logs does.
fn fault(problem: Problem) -> Fault {
    match problem {
        Problem::NoGroup(_) => not_found("The specified log group does not exist."),
        Problem::NoStream(_) => not_found("The specified log stream does not exist."),
        Problem::NoFilter(_) => not_found("The specified metric filter does not exist."),
        Problem::NoQuery(id) => not_found(format!("Query {id} does not exist.")),
        Problem::Exists(name) => Fault::bad_request(
            "ResourceAlreadyExistsException",
            format!("The specified resource already exists: {name}"),
        ),
        Problem::Invalid(message) => invalid(message),
        Problem::Internal(e) => Fault::internal(e),
    }
}

fn not_found(message: impl Into<String>) -> Fault {
    Fault::bad_request("ResourceNotFoundException", message)
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterException", message)
}

/// The group a request names: `logGroupName`, or `logGroupIdentifier`
/// (a name or an ARN).
fn group_name(input: &Input) -> Result<String, Fault> {
    if let Some(name) = input.text("logGroupName").filter(|n| !n.is_empty()) {
        return Ok(name.to_owned());
    }
    let id = input
        .text("logGroupIdentifier")
        .filter(|n| !n.is_empty())
        .ok_or_else(|| invalid("logGroupName or logGroupIdentifier is required"))?;
    Ok(name_of(id))
}

/// A group's name from its name or ARN.
fn name_of(id: &str) -> String {
    match id.split_once(":log-group:") {
        Some((_, rest)) => rest.trim_end_matches(":*").to_owned(),
        None => id.to_owned(),
    }
}

/// `tags` as a JSON object of texts.
fn tag_object(input: &Input, field: &str) -> Map<String, Value> {
    input
        .object(field)
        .map(|tags| {
            tags.iter()
                .filter(|(_, v)| v.is_string())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn run(operation: &str, ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    match operation {
        "CreateLogGroup" => groups::create(ctx, input),
        "DeleteLogGroup" => groups::delete(ctx, input),
        "DescribeLogGroups" => groups::describe(ctx, input),
        "PutRetentionPolicy" => groups::put_retention(ctx, input),
        "DeleteRetentionPolicy" => groups::delete_retention(ctx, input),
        "AssociateKmsKey" => groups::associate_key(ctx, input),
        "DisassociateKmsKey" => groups::disassociate_key(ctx, input),
        "TagLogGroup" => groups::tag_group(ctx, input),
        "UntagLogGroup" => groups::untag_group(ctx, input),
        "ListTagsLogGroup" => groups::list_group_tags(ctx, input),
        "TagResource" => groups::tag(ctx, input),
        "UntagResource" => groups::untag(ctx, input),
        "ListTagsForResource" => groups::list_tags(ctx, input),
        "CreateLogStream" => events::create_stream(ctx, input),
        "DeleteLogStream" => events::delete_stream(ctx, input),
        "DescribeLogStreams" => events::describe_streams(ctx, input),
        "PutLogEvents" => events::put(ctx, input),
        "GetLogEvents" => events::get(ctx, input),
        "FilterLogEvents" => events::filter(ctx, input),
        "StartQuery" => queries::start(ctx, input),
        "GetQueryResults" => queries::results(ctx, input),
        "StopQuery" => queries::stop(ctx, input),
        "DescribeQueries" => queries::describe(ctx, input),
        "PutMetricFilter" => queries::put_metric_filter(ctx, input),
        "DeleteMetricFilter" => queries::delete_metric_filter(ctx, input),
        "DescribeMetricFilters" => queries::describe_metric_filters(ctx, input),
        "TestMetricFilter" => queries::test_metric_filter(input),
        "DescribeSubscriptionFilters" => {
            groups::exists(ctx, input)?;
            Ok(serde_json::json!({ "subscriptionFilters": [] }))
        }
        other => Err(Fault::bad_request(
            "UnknownOperationException",
            format!(
                "ferrocloud's CloudWatch Logs doesn't support {other} yet. What it does: /_ferrocloud/services"
            ),
        )),
    }
}

/// The request's fields, from JSON or CBOR.
fn input(call: &Call) -> Result<Input, Fault> {
    if call.route.protocol == Protocol::Cbor {
        return match crate::cbor::decode(&call.body) {
            Ok(Value::Object(map)) => Ok(Input::from_map(map)),
            Ok(Value::Null) => Ok(Input::empty()),
            _ => Err(Fault::bad_request(
                "SerializationException",
                "the request body isn't a CBOR map",
            )),
        };
    }
    Input::of(call)
}

/// Runs one request in one transaction: a write that fails changes
/// nothing.
fn respond(call: &Call, store: &Store) -> Result<Value, Fault> {
    let input = input(call)?;
    let (result, metrics) = {
        let db = store.db();
        let tx = db
            .unchecked_transaction()
            .map_err(|e| Fault::internal(e.to_string()))?;
        let ctx = Ctx {
            db: &tx,
            now: crate::clock::now_millis(),
            region: call.route.region.clone(),
            metrics: Default::default(),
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
    let _ = crate::metrics::records::record(store, &metrics);
    result
}

impl Service for Logs {
    fn name(&self) -> &'static str {
        "logs"
    }

    fn title(&self) -> &'static str {
        "CloudWatch Logs"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["logs"]
    }

    fn target_prefixes(&self) -> &'static [&'static str] {
        &["Logs_20140328"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        crate::journal::records::init(store)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            let result = respond(&call, store)?;
            Ok(match call.route.protocol {
                Protocol::Cbor => Reply::ok(Protocol::Cbor, crate::cbor::encode(&result, &[])),
                _ => Reply::ok(Protocol::Json11, result.to_string()),
            })
        })
    }

    fn tick(&self, store: &Store, now_ms: u64) {
        let _ = crate::journal::records::forget(store, now_ms);
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store)
    }

    fn browse(&self, store: &Store, path: &str) -> Result<Value, String> {
        inventory::browse(store, path)
    }
}

const OPERATIONS: &[&str] = &[
    "AssociateKmsKey",
    "CreateLogGroup",
    "CreateLogStream",
    "DeleteLogGroup",
    "DeleteLogStream",
    "DeleteMetricFilter",
    "DeleteRetentionPolicy",
    "DescribeLogGroups",
    "DescribeLogStreams",
    "DescribeMetricFilters",
    "DescribeQueries",
    "DescribeSubscriptionFilters",
    "DisassociateKmsKey",
    "FilterLogEvents",
    "GetLogEvents",
    "GetQueryResults",
    "ListTagsForResource",
    "ListTagsLogGroup",
    "PutLogEvents",
    "PutMetricFilter",
    "PutRetentionPolicy",
    "StartQuery",
    "StopQuery",
    "TagLogGroup",
    "TagResource",
    "TestMetricFilter",
    "UntagLogGroup",
    "UntagResource",
];

#[cfg(test)]
mod tests {
    #[test]
    fn operations_are_sorted() {
        let mut sorted = super::OPERATIONS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, super::OPERATIONS);
    }

    #[test]
    fn reads_group_ids() {
        assert_eq!(super::name_of("/aws/lambda/f"), "/aws/lambda/f");
        assert_eq!(
            super::name_of("arn:aws:logs:us-east-1:000000000000:log-group:/app:*"),
            "/app"
        );
    }
}
