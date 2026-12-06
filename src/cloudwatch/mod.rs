//! CloudWatch: metrics, metric math, alarms and dashboards, over the
//! metrics core (`crate::metrics`) every service writes to.
//!
//! - `wire.rs`: the three protocols (RPC v2 CBOR, JSON 1.0, query) read
//!   into one input and written back from one value.
//! - `metrics.rs`: PutMetricData, GetMetricStatistics, GetMetricData,
//!   ListMetrics.
//! - `math.rs`: metric math for GetMetricData and alarms.
//! - `alarms.rs`: metric alarms, evaluated for real, with history and tags.
//! - `dashboards.rs`: dashboards, kept as their JSON body.
//! - `records.rs`: alarms, their history, and dashboards in SQLite.
//! - `inventory.rs`: what the web console lists, and a service's
//!   monitoring numbers.

mod alarms;
mod dashboards;
mod inventory;
mod math;
mod metrics;
mod records;
mod wire;

use serde_json::Value;

use crate::json_input::Input;
use crate::protocol::Fault;
use crate::service::{Call, Handled, Listing, Service};
use crate::store::Store;

/// What every operation needs.
pub struct Ctx<'a> {
    pub store: &'a Store,
    /// Milliseconds since 1970.
    pub now: u64,
    pub region: String,
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterValueException", message)
        .query_code("InvalidParameterValue")
}

fn missing(name: &str) -> Fault {
    Fault::bad_request(
        "MissingRequiredParameterException",
        format!("The parameter {name} is required."),
    )
    .query_code("MissingParameter")
}

fn required<'a>(input: &'a Input, name: &str) -> Result<&'a str, Fault> {
    input
        .text(name)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| missing(name))
}

fn run(operation: &str, ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    match operation {
        "PutMetricData" => metrics::put(ctx, input),
        "GetMetricStatistics" => metrics::statistics(ctx, input),
        "GetMetricData" => metrics::data(ctx, input),
        "ListMetrics" => metrics::list(ctx, input),
        "PutMetricAlarm" => alarms::put(ctx, input),
        "DescribeAlarms" => alarms::describe(ctx, input),
        "DescribeAlarmsForMetric" => alarms::for_metric(ctx, input),
        "DeleteAlarms" => alarms::delete(ctx, input),
        "SetAlarmState" => alarms::set_state(ctx, input),
        "DescribeAlarmHistory" => alarms::describe_history(ctx, input),
        "EnableAlarmActions" => alarms::actions(ctx, input, true),
        "DisableAlarmActions" => alarms::actions(ctx, input, false),
        "TagResource" => alarms::tag(ctx, input),
        "UntagResource" => alarms::untag(ctx, input),
        "ListTagsForResource" => alarms::list_tags(ctx, input),
        "PutDashboard" => dashboards::put(ctx, input),
        "GetDashboard" => dashboards::get(ctx, input),
        "ListDashboards" => dashboards::list(ctx, input),
        "DeleteDashboards" => dashboards::delete(ctx, input),
        other => Err(Fault::bad_request(
            "UnknownOperationException",
            format!("ferrocloud's CloudWatch doesn't support {other} yet. What it does: /_ferrocloud/services"),
        )
        .query_code("InvalidAction")),
    }
}

pub struct CloudWatch;

impl Service for CloudWatch {
    fn name(&self) -> &'static str {
        "cloudwatch"
    }

    fn title(&self) -> &'static str {
        "CloudWatch"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["monitoring"]
    }

    fn target_prefixes(&self) -> &'static [&'static str] {
        &["GraniteServiceVersion20100801"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        crate::metrics::records::init(store)?;
        records::init(store)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            let protocol = call.route.protocol;
            let input = wire::input(&call)?;
            let operation = match call.route.operation.clone() {
                Some(op) => op,
                None => crate::query::Params::of(&call)
                    .get("Action")
                    .unwrap_or_default()
                    .to_owned(),
            };
            let ctx = Ctx {
                store,
                now: crate::clock::now_millis(),
                region: call.route.region.clone(),
            };
            let result = run(&operation, &ctx, &input)?;
            Ok(wire::reply(protocol, &operation, &result, &call.request_id))
        })
    }

    fn tick(&self, store: &Store, now_ms: u64) {
        let ctx = Ctx {
            store,
            now: now_ms,
            region: crate::DEFAULT_REGION.to_owned(),
        };
        alarms::evaluate_all(&ctx);
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store)
    }

    fn browse(&self, store: &Store, path: &str) -> Result<Value, String> {
        inventory::browse(store, path)
    }
}

const OPERATIONS: &[&str] = &[
    "DeleteAlarms",
    "DeleteDashboards",
    "DescribeAlarmHistory",
    "DescribeAlarms",
    "DescribeAlarmsForMetric",
    "DisableAlarmActions",
    "EnableAlarmActions",
    "GetDashboard",
    "GetMetricData",
    "GetMetricStatistics",
    "ListDashboards",
    "ListMetrics",
    "ListTagsForResource",
    "PutDashboard",
    "PutMetricAlarm",
    "PutMetricData",
    "SetAlarmState",
    "TagResource",
    "UntagResource",
];
