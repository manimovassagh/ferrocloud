//! Metric alarms: their settings, their evaluation, their history, tags.
//!
//! Alarms are evaluated for real, every tick and before they're
//! described: the last `EvaluationPeriods` periods of the metric (the
//! current one included, so an alarm answers at once), compared with the
//! threshold, `DatapointsToAlarm` of them to alarm, and missing data
//! treated as `TreatMissingData` says. Actions are kept; with no SNS
//! here yet, a transition notes in the history that its action wasn't
//! sent.

use serde_json::{Map, Value, json};

use super::metrics::{Stat, run_queries};
use super::records::{self, Alarm, HistoryItem};
use super::wire::{dimensions, dimensions_json, flag, number, objects, texts, time, whole};
use super::{Ctx, invalid, missing, required};
use crate::json_input::{Input, epoch};
use crate::protocol::Fault;
use crate::{ACCOUNT, clock};

const STATES: [&str; 3] = ["OK", "ALARM", "INSUFFICIENT_DATA"];
const OPERATORS: [(&str, &str); 4] = [
    ("GreaterThanThreshold", "greater than"),
    ("GreaterThanOrEqualToThreshold", "greater than or equal to"),
    ("LessThanThreshold", "less than"),
    ("LessThanOrEqualToThreshold", "less than or equal to"),
];

fn internal(e: String) -> Fault {
    Fault::internal(e)
}

fn arn(ctx: &Ctx, name: &str) -> String {
    format!("arn:aws:cloudwatch:{}:{ACCOUNT}:alarm:{name}", ctx.region)
}

/// The settings `PutMetricAlarm` was given, checked, with proper types.
fn settings(ctx: &Ctx, input: &Input, name: &str) -> Result<Map<String, Value>, Fault> {
    let mut c = Map::new();
    let operator = required(input, "ComparisonOperator")?;
    if !OPERATORS.iter().any(|(o, _)| *o == operator) {
        return Err(invalid(format!(
            "The value {operator} for parameter ComparisonOperator isn't one ferrocloud evaluates: anomaly detection bands aren't here yet."
        )));
    }
    let periods = whole(input.value("EvaluationPeriods"))
        .filter(|n| *n >= 1)
        .ok_or_else(|| missing("EvaluationPeriods"))?;
    let threshold = number(input.value("Threshold")).ok_or_else(|| missing("Threshold"))?;
    let to_alarm = whole(input.value("DatapointsToAlarm")).unwrap_or(periods);
    if !(1..=periods).contains(&to_alarm) {
        return Err(invalid(
            "DatapointsToAlarm must be between 1 and EvaluationPeriods.",
        ));
    }
    let treat = input.text("TreatMissingData").unwrap_or("missing");
    if !["missing", "ignore", "breaching", "notBreaching"].contains(&treat) {
        return Err(invalid(format!(
            "The value {treat} for parameter TreatMissingData is invalid."
        )));
    }
    c.insert("AlarmName".into(), json!(name));
    c.insert("AlarmArn".into(), json!(arn(ctx, name)));
    if let Some(description) = input.text("AlarmDescription") {
        c.insert("AlarmDescription".into(), json!(description));
    }
    c.insert(
        "ActionsEnabled".into(),
        json!(flag(input.value("ActionsEnabled")).unwrap_or(true)),
    );
    for field in ["OKActions", "AlarmActions", "InsufficientDataActions"] {
        c.insert(field.into(), json!(texts(input.value(field))));
    }
    let metrics = objects(input.value("Metrics"));
    match (input.text("MetricName"), metrics.is_empty()) {
        (Some(metric), true) => {
            let namespace = required(input, "Namespace")?;
            let statistic = input.text("Statistic");
            let extended = input.text("ExtendedStatistic");
            match (statistic, extended) {
                (Some(s), None) => c.insert("Statistic".into(), json!(s)),
                (None, Some(e)) => c.insert("ExtendedStatistic".into(), json!(e)),
                _ => {
                    return Err(Fault::bad_request(
                        "InvalidParameterCombinationException",
                        "Exactly one of Statistic and ExtendedStatistic must be given.",
                    )
                    .query_code("InvalidParameterCombination"));
                }
            };
            let period = whole(input.value("Period")).ok_or_else(|| missing("Period"))?;
            c.insert("MetricName".into(), json!(metric));
            c.insert("Namespace".into(), json!(namespace));
            c.insert(
                "Dimensions".into(),
                dimensions_json(&dimensions(input.value("Dimensions"))),
            );
            c.insert("Period".into(), json!(period));
            if let Some(unit) = input.text("Unit") {
                c.insert("Unit".into(), json!(unit));
            }
        }
        (None, false) => {
            c.insert(
                "Metrics".into(),
                input.value("Metrics").cloned().unwrap_or(Value::Null),
            );
        }
        _ => {
            return Err(Fault::bad_request(
                "InvalidParameterCombinationException",
                "Exactly one of MetricName and Metrics must be given.",
            )
            .query_code("InvalidParameterCombination"));
        }
    }
    c.insert("EvaluationPeriods".into(), json!(periods));
    c.insert("DatapointsToAlarm".into(), json!(to_alarm));
    c.insert("Threshold".into(), json!(threshold));
    c.insert("ComparisonOperator".into(), json!(operator));
    c.insert("TreatMissingData".into(), json!(treat));
    if let Some(low) = input.text("EvaluateLowSampleCountPercentile") {
        c.insert("EvaluateLowSampleCountPercentile".into(), json!(low));
    }
    Ok(c)
}

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = required(input, "AlarmName")?;
    if name.len() > 255 {
        return Err(invalid("AlarmName must be at most 255 characters long."));
    }
    let config = settings(ctx, input, name)?;
    let existing = records::alarm(ctx.store, name).map_err(internal)?;
    let created = existing.is_none();
    let mut alarm = existing.unwrap_or_else(|| Alarm {
        name: name.to_owned(),
        config: Map::new(),
        state: "INSUFFICIENT_DATA".into(),
        reason: "Unchecked: Initial alarm creation".into(),
        reason_data: None,
        state_updated: ctx.now,
        transitioned: ctx.now,
        config_updated: ctx.now,
        held_until: 0,
        tags: crate::json_input::tags(&input.objects("Tags"))
            .into_iter()
            .map(|(k, v)| (k, json!(v)))
            .collect(),
    });
    alarm.config = config;
    alarm.config_updated = ctx.now;
    records::save_alarm(ctx.store, &alarm).map_err(internal)?;
    history(
        ctx,
        name,
        "ConfigurationUpdate",
        &format!(
            "Alarm \"{name}\" {}",
            if created { "created" } else { "updated" }
        ),
        json!({
            "version": "1.0",
            "type": if created { "Create" } else { "Update" },
            "updatedAlarm": alarm.config,
        }),
    );
    evaluate(ctx, alarm);
    Ok(json!({}))
}

fn history(ctx: &Ctx, name: &str, kind: &str, summary: &str, data: Value) {
    let _ = records::add_history(
        ctx.store,
        &HistoryItem {
            name: name.to_owned(),
            time: ctx.now,
            kind: kind.to_owned(),
            summary: summary.to_owned(),
            data: data.to_string(),
        },
    );
}

/// An alarm as `DescribeAlarms` gives it.
fn shown(alarm: &Alarm) -> Value {
    let mut out = Value::Object(alarm.config.clone());
    out["StateValue"] = json!(alarm.state);
    out["StateReason"] = json!(alarm.reason);
    if let Some(data) = &alarm.reason_data {
        out["StateReasonData"] = json!(data);
    }
    out["StateUpdatedTimestamp"] = epoch(alarm.state_updated);
    out["StateTransitionedTimestamp"] = epoch(alarm.transitioned);
    out["AlarmConfigurationUpdatedTimestamp"] = epoch(alarm.config_updated);
    out
}

/// `06/12/26 10:31:00`, as alarm reasons give times.
fn short_time(seconds: u64) -> String {
    let iso = clock::iso8601(seconds);
    let (date, rest) = iso.split_once('T').unwrap_or((&iso, ""));
    let parts: Vec<&str> = date.split('-').collect();
    match parts.as_slice() {
        [y, m, d] => format!(
            "{d}/{m}/{} {}",
            &y[y.len().saturating_sub(2)..],
            rest.trim_end_matches('Z')
        ),
        _ => iso,
    }
}

/// The alarm's metric, a value per period over the window.
fn values(
    ctx: &Ctx,
    config: &Map<String, Value>,
    start: u64,
    end: u64,
) -> Result<(u64, super::math::Series, String), Fault> {
    if let Some(metrics) = config.get("Metrics").and_then(Value::as_array) {
        let queries: Vec<&Map<String, Value>> =
            metrics.iter().filter_map(Value::as_object).collect();
        let period = queries
            .iter()
            .find_map(|q| {
                whole(q.get("Period"))
                    .or_else(|| q.get("MetricStat").and_then(|s| whole(s.get("Period"))))
            })
            .unwrap_or(60) as u64;
        let results = run_queries(ctx, &queries, start - start % period, end)?;
        let (_, label, series) = results
            .into_iter()
            .next()
            .ok_or_else(|| invalid("The alarm's Metrics return no data."))?;
        return Ok((period, series, label));
    }
    let statistic = config
        .get("Statistic")
        .or_else(|| config.get("ExtendedStatistic"))
        .and_then(Value::as_str)
        .unwrap_or("Average");
    let mut stat = Map::new();
    stat.insert(
        "Metric".into(),
        json!({ "Namespace": config["Namespace"], "MetricName": config["MetricName"], "Dimensions": config["Dimensions"] }),
    );
    stat.insert("Period".into(), config["Period"].clone());
    stat.insert("Stat".into(), json!(statistic));
    if let Some(unit) = config.get("Unit") {
        stat.insert("Unit".into(), unit.clone());
    }
    let stat = Stat::from(&stat)?;
    let period = stat.period;
    Ok((period, stat.series(ctx, start, end)?, statistic.to_owned()))
}

/// The state the alarm's data says it's in, with the reason, or None to
/// leave it as it is.
fn judge(ctx: &Ctx, alarm: &Alarm) -> Result<Option<(String, String, Value)>, Fault> {
    let c = &alarm.config;
    let periods = whole(c.get("EvaluationPeriods")).unwrap_or(1).max(1) as u64;
    let to_alarm = whole(c.get("DatapointsToAlarm"))
        .unwrap_or(periods as i64)
        .max(1) as u64;
    let threshold = number(c.get("Threshold")).unwrap_or(0.0);
    let operator = c
        .get("ComparisonOperator")
        .and_then(Value::as_str)
        .unwrap_or("GreaterThanThreshold");
    let words = OPERATORS
        .iter()
        .find(|(o, _)| *o == operator)
        .map_or("greater than", |(_, w)| *w);
    let treat = c
        .get("TreatMissingData")
        .and_then(Value::as_str)
        .unwrap_or("missing");
    let now = ctx.now / 1000;
    let period = whole(c.get("Period")).unwrap_or(60).max(1) as u64;
    let first = (now - now % period).saturating_sub((periods - 1) * period);
    let (period, series, statistic) = values(ctx, c, first, now + 1)?;
    let first = (now - now % period).saturating_sub((periods - 1) * period);
    let window: Vec<(u64, Option<f64>)> = (0..periods)
        .map(|k| first + k * period)
        .map(|t| (t, series.get(&t).copied()))
        .collect();
    let breaches = |v: f64| match operator {
        "GreaterThanThreshold" => v > threshold,
        "GreaterThanOrEqualToThreshold" => v >= threshold,
        "LessThanThreshold" => v < threshold,
        _ => v <= threshold,
    };
    let present: Vec<(u64, f64)> = window
        .iter()
        .filter_map(|(t, v)| v.map(|v| (*t, v)))
        .collect();
    let unknown = window.len() - present.len();
    let data = json!({
        "version": "1.0",
        "queryDate": clock::iso8601_millis(ctx.now),
        "startDate": clock::iso8601(first),
        "statistic": statistic,
        "period": period,
        "recentDatapoints": present.iter().rev().map(|(_, v)| v).collect::<Vec<_>>(),
        "threshold": threshold,
        "evaluatedDatapoints": present.iter().rev().map(|(t, v)| json!({ "timestamp": clock::iso8601(*t), "value": v })).collect::<Vec<_>>(),
    });
    if present.is_empty() {
        let verdict = match treat {
            "ignore" => return Ok(None),
            "breaching" => "ALARM",
            "notBreaching" => "OK",
            _ => "INSUFFICIENT_DATA",
        };
        let reason = match verdict {
            "INSUFFICIENT_DATA" => format!(
                "Insufficient Data: {unknown} datapoint{} unknown.",
                if unknown == 1 { " was" } else { "s were" }
            ),
            _ => format!(
                "No data in the last {periods} period{}, treated as {treat}.",
                if periods == 1 { "" } else { "s" }
            ),
        };
        return Ok(Some((verdict.to_owned(), reason, data)));
    }
    let mut breaching = present.iter().filter(|(_, v)| breaches(*v)).count() as u64;
    if treat == "breaching" {
        breaching += unknown as u64;
    }
    let listed: Vec<String> = present
        .iter()
        .rev()
        .map(|(t, v)| format!("{v:?} ({})", short_time(*t)))
        .collect();
    let alarmed = breaching >= to_alarm;
    let count = present.len();
    let reason = format!(
        "Threshold Crossed: {} [{}] {} {}{words} the threshold ({threshold:?}).",
        if count == 1 {
            "1 datapoint".to_owned()
        } else {
            format!("{count} out of the last {periods} datapoints")
        },
        listed.join(", "),
        if count == 1 { "was" } else { "were" },
        if alarmed { "" } else { "not " },
    );
    Ok(Some((
        if alarmed { "ALARM" } else { "OK" }.to_owned(),
        reason,
        data,
    )))
}

/// Works out an alarm's state again, and saves it if it changed.
fn evaluate(ctx: &Ctx, mut alarm: Alarm) -> Alarm {
    if alarm.held_until > ctx.now {
        return alarm;
    }
    let Ok(Some((state, reason, data))) = judge(ctx, &alarm) else {
        return alarm;
    };
    if state == alarm.state && reason == alarm.reason {
        return alarm;
    }
    change(ctx, &mut alarm, &state, reason, Some(data.to_string()));
    alarm
}

fn change(ctx: &Ctx, alarm: &mut Alarm, state: &str, reason: String, data: Option<String>) {
    let old = (alarm.state.clone(), alarm.reason.clone());
    let moved = old.0 != state;
    alarm.state = state.to_owned();
    alarm.reason = reason;
    alarm.reason_data = data;
    if moved {
        alarm.state_updated = ctx.now;
        alarm.transitioned = ctx.now;
    }
    let _ = records::save_alarm(ctx.store, alarm);
    if !moved {
        return;
    }
    history(
        ctx,
        &alarm.name,
        "StateUpdate",
        &format!("Alarm updated from {} to {state}", old.0),
        json!({
            "version": "1.0",
            "oldState": { "stateValue": old.0, "stateReason": old.1 },
            "newState": { "stateValue": state, "stateReason": alarm.reason },
        }),
    );
    let field = match state {
        "OK" => "OKActions",
        "ALARM" => "AlarmActions",
        _ => "InsufficientDataActions",
    };
    if flag(alarm.config.get("ActionsEnabled")) != Some(false) {
        for action in texts(alarm.config.get(field)) {
            history(
                ctx,
                &alarm.name,
                "Action",
                &format!("Action {action} kept but not sent: ferrocloud has no SNS yet"),
                json!({
                    "actionState": "Failed",
                    "notificationResource": action,
                    "stateUpdateTimestamp": ctx.now,
                }),
            );
        }
    }
}

/// Every alarm's state, worked out again.
pub fn evaluate_all(ctx: &Ctx) -> Vec<Alarm> {
    records::alarms(ctx.store)
        .unwrap_or_default()
        .into_iter()
        .map(|a| evaluate(ctx, a))
        .collect()
}

fn page(input: &Input, all: Vec<Value>, field: &str) -> Result<Value, Fault> {
    let most = whole(input.value("MaxRecords")).unwrap_or(50);
    if !(1..=100).contains(&most) {
        return Err(invalid(
            "The parameter MaxRecords must be between 1 and 100.",
        ));
    }
    let start: usize = input
        .text("NextToken")
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let most = most as usize;
    let mut out = json!({ field: all.iter().skip(start).take(most).collect::<Vec<_>>() });
    if start + most < all.len() {
        out["NextToken"] = json!((start + most).to_string());
    }
    Ok(out)
}

pub fn describe(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let names = texts(input.value("AlarmNames"));
    let prefix = input.text("AlarmNamePrefix");
    let state = input.text("StateValue");
    if let Some(state) = state
        && !STATES.contains(&state)
    {
        return Err(invalid(format!(
            "The value {state} for parameter StateValue is invalid."
        )));
    }
    let action = input.text("ActionPrefix");
    let types = texts(input.value("AlarmTypes"));
    let wanted: Vec<Value> = if !types.is_empty() && !types.iter().any(|t| t == "MetricAlarm") {
        Vec::new()
    } else {
        evaluate_all(ctx)
            .iter()
            .filter(|a| names.is_empty() || names.contains(&a.name))
            .filter(|a| prefix.is_none_or(|p| a.name.starts_with(p)))
            .filter(|a| state.is_none_or(|s| a.state == s))
            .filter(|a| {
                action.is_none_or(|p| {
                    ["OKActions", "AlarmActions", "InsufficientDataActions"]
                        .iter()
                        .flat_map(|f| texts(a.config.get(*f)))
                        .any(|x| x.starts_with(p))
                })
            })
            .map(shown)
            .collect()
    };
    let mut out = page(input, wanted, "MetricAlarms")?;
    out["CompositeAlarms"] = json!([]);
    Ok(out)
}

pub fn for_metric(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = required(input, "MetricName")?;
    let namespace = required(input, "Namespace")?;
    let mut want = dimensions(input.value("Dimensions"));
    want.sort();
    let found: Vec<Value> = evaluate_all(ctx)
        .iter()
        .filter(|a| a.config.get("MetricName").and_then(Value::as_str) == Some(name))
        .filter(|a| a.config.get("Namespace").and_then(Value::as_str) == Some(namespace))
        .filter(|a| {
            let mut have = dimensions(a.config.get("Dimensions"));
            have.sort();
            have == want
        })
        .filter(|a| {
            input
                .text("Statistic")
                .is_none_or(|s| a.config.get("Statistic").and_then(Value::as_str) == Some(s))
        })
        .filter(|a| {
            whole(input.value("Period")).is_none_or(|p| whole(a.config.get("Period")) == Some(p))
        })
        .map(shown)
        .collect();
    Ok(json!({ "MetricAlarms": found }))
}

fn not_found(what: &str) -> Fault {
    Fault::new(
        404,
        "ResourceNotFoundException",
        format!("{what} does not exist."),
    )
    .query_code("ResourceNotFound")
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let names = texts(input.value("AlarmNames"));
    for name in &names {
        if records::alarm(ctx.store, name).map_err(internal)?.is_none() {
            return Err(not_found(&format!("Alarm {name}")));
        }
    }
    for name in &names {
        records::delete_alarm(ctx.store, name).map_err(internal)?;
    }
    Ok(json!({}))
}

pub fn set_state(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = required(input, "AlarmName")?;
    let state = required(input, "StateValue")?;
    if !STATES.contains(&state) {
        return Err(invalid(format!(
            "The value {state} for parameter StateValue is invalid."
        )));
    }
    let reason = required(input, "StateReason")?.to_owned();
    let mut alarm = records::alarm(ctx.store, name)
        .map_err(internal)?
        .ok_or_else(|| not_found(&format!("Alarm {name}")))?;
    // It holds until the alarm's next evaluation: one period on.
    let period = whole(alarm.config.get("Period")).unwrap_or(60).max(1) as u64;
    alarm.held_until = ctx.now + period * 1000;
    change(
        ctx,
        &mut alarm,
        state,
        reason,
        input.text("StateReasonData").map(str::to_owned),
    );
    Ok(json!({}))
}

pub fn actions(ctx: &Ctx, input: &Input, on: bool) -> Result<Value, Fault> {
    for name in texts(input.value("AlarmNames")) {
        if let Some(mut alarm) = records::alarm(ctx.store, &name).map_err(internal)? {
            alarm.config.insert("ActionsEnabled".into(), json!(on));
            records::save_alarm(ctx.store, &alarm).map_err(internal)?;
        }
    }
    Ok(json!({}))
}

pub fn describe_history(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let kind = input.text("HistoryItemType");
    let from = time(input.value("StartDate")).map(|t| (t * 1000.0) as u64);
    let to = time(input.value("EndDate")).map(|t| (t * 1000.0) as u64);
    let mut items: Vec<Value> = records::history(ctx.store, input.text("AlarmName"))
        .map_err(internal)?
        .into_iter()
        .filter(|h| kind.is_none_or(|k| h.kind == k))
        .filter(|h| from.is_none_or(|f| h.time >= f) && to.is_none_or(|t| h.time <= t))
        .map(|h| {
            json!({
                "AlarmName": h.name,
                "AlarmType": "MetricAlarm",
                "Timestamp": epoch(h.time),
                "HistoryItemType": h.kind,
                "HistorySummary": h.summary,
                "HistoryData": h.data,
            })
        })
        .collect();
    if input.text("ScanBy") == Some("TimestampAscending") {
        items.reverse();
    }
    page(input, items, "AlarmHistoryItems")
}

/// The alarm a `ResourceARN` names.
fn by_arn(ctx: &Ctx, input: &Input) -> Result<Alarm, Fault> {
    let arn = required(input, "ResourceARN")?;
    let name = arn.split_once(":alarm:").map(|(_, n)| n).ok_or_else(|| {
        invalid(format!(
            "Invalid ARN {arn}: ferrocloud keeps tags on alarms."
        ))
    })?;
    records::alarm(ctx.store, name)
        .map_err(internal)?
        .ok_or_else(|| {
            Fault::new(
                404,
                "ResourceNotFoundException",
                format!("Alarm {name} does not exist."),
            )
        })
}

pub fn tag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let mut alarm = by_arn(ctx, input)?;
    for (key, value) in crate::json_input::tags(&objects(input.value("Tags"))) {
        alarm.tags.insert(key, json!(value));
    }
    records::save_alarm(ctx.store, &alarm).map_err(internal)?;
    Ok(json!({}))
}

pub fn untag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let mut alarm = by_arn(ctx, input)?;
    for key in texts(input.value("TagKeys")) {
        alarm.tags.remove(&key);
    }
    records::save_alarm(ctx.store, &alarm).map_err(internal)?;
    Ok(json!({}))
}

pub fn list_tags(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let alarm = by_arn(ctx, input)?;
    let tags: Vec<Value> = alarm
        .tags
        .iter()
        .map(|(k, v)| json!({ "Key": k, "Value": v }))
        .collect();
    Ok(json!({ "Tags": tags }))
}
