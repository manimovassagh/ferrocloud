//! Logs Insights queries, which run at once and keep what they found for
//! a day; and metric filters, which count matching lines into CloudWatch.

use serde_json::{Value, json};

use super::{Ctx, fault, group_name, invalid, name_of};
use crate::journal::pattern::Pattern;
use crate::journal::records::{self, Problem, QueryRun};
use crate::json_input::Input;
use crate::protocol::Fault;

pub fn start(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let mut groups: Vec<String> = input.texts("logGroupNames");
    groups.extend(
        input
            .texts("logGroupIdentifiers")
            .iter()
            .map(|id| name_of(id)),
    );
    if let Some(name) = input.text("logGroupName") {
        groups.push(name.to_owned());
    }
    if groups.is_empty() {
        return Err(invalid(
            "logGroupName, logGroupNames or logGroupIdentifiers is required",
        ));
    }
    let text = input.required("queryString", "InvalidParameterException")?;
    let start = input
        .number("startTime")
        .ok_or_else(|| invalid("startTime is required"))?;
    let end = input
        .number("endTime")
        .ok_or_else(|| invalid("endTime is required"))?;
    if end < start {
        return Err(invalid("endTime must be after startTime"));
    }
    // Seconds here, with the whole of the last second.
    let span = (start.max(0) as u64 * 1000, end.max(0) as u64 * 1000 + 999);
    let limit = input.number("limit").map(|n| n.clamp(1, 10_000) as usize);
    let id = crate::protocol::request_id();
    records::run_query(ctx.db, &ctx.region, &id, &groups, text, span, limit, ctx.now).map_err(
        |problem| match problem {
            Problem::Invalid(message) => {
                Fault::bad_request("MalformedQueryException", message.clone()).with(
                    "queryCompileError",
                    json!({ "location": { "startCharOffset": 0, "endCharOffset": text.len() }, "message": message }),
                )
            }
            other => fault(other),
        },
    )?;
    Ok(json!({ "queryId": id }))
}

pub fn results(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let id = input.required("queryId", "InvalidParameterException")?;
    let run = records::query_run(ctx.db, &ctx.region, id).map_err(fault)?;
    let rows: Vec<Value> = run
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
    Ok(json!({
        "results": rows,
        "statistics": {
            "recordsMatched": run.matched as f64,
            "recordsScanned": run.scanned as f64,
            "bytesScanned": run.bytes as f64,
        },
        "status": run.status,
    }))
}

pub fn stop(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let id = input.required("queryId", "InvalidParameterException")?;
    records::query_run(ctx.db, &ctx.region, id).map_err(fault)?;
    // It ran to the end when it started: there's nothing to stop.
    Ok(json!({ "success": false }))
}

fn query_info(run: &QueryRun) -> Value {
    json!({
        "queryId": run.id,
        "queryString": run.query,
        "status": run.status,
        "createTime": run.created,
        "logGroupName": run.groups.first(),
    })
}

pub fn describe(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = input.text("logGroupName");
    let status = input.text("status");
    let limit = input.number("maxResults").unwrap_or(1000).clamp(1, 1000) as usize;
    let runs = records::query_runs(ctx.db, &ctx.region).map_err(fault)?;
    let queries: Vec<Value> = runs
        .iter()
        .filter(|r| group.is_none_or(|g| r.groups.iter().any(|n| n == g)))
        .filter(|r| status.is_none_or(|s| r.status == s))
        .take(limit)
        .map(query_info)
        .collect();
    Ok(json!({ "queries": queries }))
}

pub fn put_metric_filter(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = group_name(input)?;
    let name = input.required("filterName", "InvalidParameterException")?;
    let pattern = input.text("filterPattern").unwrap_or_default();
    let metrics: Vec<Value> = input
        .objects("metricTransformations")
        .into_iter()
        .map(|m| Value::Object(m.clone()))
        .collect();
    if metrics.len() != 1 {
        return Err(invalid("metricTransformations takes exactly one metric"));
    }
    for metric in &metrics {
        for field in ["metricName", "metricNamespace", "metricValue"] {
            if metric[field].as_str().is_none_or(str::is_empty) {
                return Err(invalid(format!("{field} is required")));
            }
        }
    }
    records::put_metric_filter(
        ctx.db,
        &ctx.region,
        &group,
        name,
        pattern,
        &metrics,
        ctx.now,
    )
    .map_err(fault)?;
    Ok(json!({}))
}

pub fn delete_metric_filter(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = group_name(input)?;
    let name = input.required("filterName", "InvalidParameterException")?;
    records::delete_metric_filter(ctx.db, &ctx.region, &group, name).map_err(fault)?;
    Ok(json!({}))
}

pub fn describe_metric_filters(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = input.text("logGroupName").unwrap_or_default();
    if !group.is_empty() {
        records::group(ctx.db, &ctx.region, group).map_err(fault)?;
    }
    let prefix = input.text("filterNamePrefix").unwrap_or_default();
    let metric = input.text("metricName");
    let namespace = input.text("metricNamespace");
    let filters = records::metric_filters_with_groups(ctx.db, &ctx.region, group).map_err(fault)?;
    let found: Vec<Value> = filters
        .iter()
        .filter(|(_, f)| f.name.starts_with(prefix))
        .filter(|(_, f)| {
            f.metrics.iter().any(|m| {
                metric.is_none_or(|n| m["metricName"] == n)
                    && namespace.is_none_or(|n| m["metricNamespace"] == n)
            })
        })
        .map(|(group, f)| {
            json!({
                "filterName": f.name,
                "filterPattern": f.pattern_text,
                "metricTransformations": f.metrics,
                "creationTime": f.created,
                "logGroupName": group,
            })
        })
        .collect();
    Ok(json!({ "metricFilters": found }))
}

pub fn test_metric_filter(input: &Input) -> Result<Value, Fault> {
    let pattern =
        Pattern::parse(input.text("filterPattern").unwrap_or_default()).map_err(invalid)?;
    let matches: Vec<Value> = input
        .texts("logEventMessages")
        .iter()
        .enumerate()
        .filter(|(_, m)| pattern.matches(m))
        .map(|(i, m)| json!({ "eventNumber": i + 1, "eventMessage": m, "extractedValues": {} }))
        .collect();
    Ok(json!({ "matches": matches }))
}
