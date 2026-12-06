//! Metrics: putting data, listing metrics, and reading them back as
//! statistics per period (`GetMetricStatistics`) or as queries with
//! metric math (`GetMetricData`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::math::{self, Lookup, Series, Val};
use super::wire::{dimensions, dimensions_json, number, objects, texts, time, whole};
use super::{Ctx, invalid, missing, required};
use crate::json_input::Input;
use crate::metrics::records::{self, Datum};
use crate::metrics::statistics::{self, buckets};
use crate::protocol::Fault;

/// The most points `GetMetricStatistics` gives in one reply.
const MAX_POINTS: u64 = 1440;

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let namespace = required(input, "Namespace")?;
    if namespace.starts_with("AWS/") {
        return Err(invalid(format!(
            "The value {namespace} for parameter Namespace is invalid: namespaces starting with AWS/ are kept for AWS's own metrics."
        )));
    }
    let data = objects(input.value("MetricData"));
    if data.is_empty() || data.len() > 1000 {
        return Err(invalid(
            "The parameter MetricData must hold between 1 and 1000 items.",
        ));
    }
    let now = ctx.now / 1000;
    let mut out = Vec::new();
    for (i, datum) in data.iter().enumerate() {
        let field = |name: &str| datum.get(name);
        let name = field("MetricName")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| missing(&format!("MetricData.member.{}.MetricName", i + 1)))?;
        let at = time(field("Timestamp")).map_or(now, |t| t as u64);
        let base = Datum {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            dimensions: dimensions(field("Dimensions")),
            unit: field("Unit").and_then(Value::as_str).map(str::to_owned),
            at,
            count: 1.0,
            sum: 0.0,
            min: 0.0,
            max: 0.0,
        };
        if base.dimensions.len() > 30 {
            return Err(invalid("A metric can have at most 30 dimensions."));
        }
        if let Some(stats) = field("StatisticValues").and_then(Value::as_object) {
            let get = |k: &str| {
                number(stats.get(k)).ok_or_else(|| {
                    missing(&format!("MetricData.member.{}.StatisticValues.{k}", i + 1))
                })
            };
            out.push(Datum {
                count: get("SampleCount")?,
                sum: get("Sum")?,
                min: get("Minimum")?,
                max: get("Maximum")?,
                ..base
            });
        } else if let Some(values) = field("Values").and_then(Value::as_array) {
            let counts: Vec<f64> = field("Counts")
                .and_then(Value::as_array)
                .map(|c| c.iter().map(|v| number(Some(v)).unwrap_or(1.0)).collect())
                .unwrap_or_default();
            for (j, value) in values.iter().enumerate() {
                let value =
                    number(Some(value)).ok_or_else(|| invalid("Values must be numbers."))?;
                let count = counts.get(j).copied().unwrap_or(1.0);
                out.push(Datum {
                    count,
                    sum: value * count,
                    min: value,
                    max: value,
                    ..base.clone()
                });
            }
        } else {
            let value = number(field("Value")).ok_or_else(|| {
                invalid(format!(
                    "The parameter MetricData.member.{}.Value is required.",
                    i + 1
                ))
            })?;
            if !value.is_finite() {
                return Err(invalid("The value of a metric must be a finite number."));
            }
            out.push(Datum {
                sum: value,
                min: value,
                max: value,
                ..base
            });
        }
    }
    records::record(ctx.store, &out).map_err(crate::protocol::Fault::internal)?;
    Ok(json!({}))
}

/// One metric and how to read it: what a `MetricStat` names.
pub struct Stat {
    pub namespace: String,
    pub name: String,
    pub dimensions: Vec<(String, String)>,
    pub period: u64,
    pub stat: String,
    pub unit: Option<String>,
}

impl Stat {
    pub fn from(map: &Map<String, Value>) -> Result<Stat, Fault> {
        let metric = map
            .get("Metric")
            .and_then(Value::as_object)
            .ok_or_else(|| missing("MetricStat.Metric"))?;
        let text = |m: &Map<String, Value>, k: &str| {
            m.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let stat = text(map, "Stat");
        if !statistics::known(&stat) {
            return Err(invalid(format!(
                "The value {stat} for parameter MetricStat.Stat is invalid."
            )));
        }
        Ok(Stat {
            namespace: text(metric, "Namespace"),
            name: text(metric, "MetricName"),
            dimensions: dimensions(metric.get("Dimensions")),
            period: period(whole(map.get("Period")))?,
            stat,
            unit: map.get("Unit").and_then(Value::as_str).map(str::to_owned),
        })
    }

    /// The statistic for each period from `start` to `end`.
    pub fn series(&self, ctx: &Ctx, start: u64, end: u64) -> Result<Series, Fault> {
        let Some(found) = records::find(ctx.store, &self.namespace, &self.name, &self.dimensions)
            .map_err(Fault::internal)?
        else {
            return Ok(Series::new());
        };
        if self
            .unit
            .as_ref()
            .is_some_and(|u| Some(u) != found.unit.as_ref())
        {
            return Ok(Series::new());
        }
        let start = start - start % self.period;
        let points = records::points(ctx.store, found.id, start, end).map_err(Fault::internal)?;
        Ok(buckets(&points, self.period)
            .into_iter()
            .filter_map(|b| b.stat(&self.stat).map(|v| (b.start, v)))
            .collect())
    }
}

fn period(given: Option<i64>) -> Result<u64, Fault> {
    let period = given.ok_or_else(|| missing("Period"))?;
    if !(period >= 60 && period % 60 == 0) && ![1, 5, 10, 20, 30].contains(&period) {
        return Err(invalid(format!(
            "The parameter Period must be 1, 5, 10, 20, 30, or a multiple of 60; it was {period}."
        )));
    }
    Ok(period as u64)
}

fn window(input: &Input) -> Result<(u64, u64), Fault> {
    let start = time(input.value("StartTime")).ok_or_else(|| missing("StartTime"))?;
    let end = time(input.value("EndTime")).ok_or_else(|| missing("EndTime"))?;
    if end <= start {
        return Err(invalid(
            "The parameter StartTime must be less than the parameter EndTime.",
        ));
    }
    Ok((start.max(0.0) as u64, end.max(0.0).ceil() as u64))
}

pub fn statistics(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let namespace = required(input, "Namespace")?;
    let name = required(input, "MetricName")?;
    let (start, end) = window(input)?;
    let period = period(whole(input.value("Period")))?;
    let simple = texts(input.value("Statistics"));
    let extended = texts(input.value("ExtendedStatistics"));
    if simple.is_empty() == extended.is_empty() {
        return Err(Fault::bad_request(
            "InvalidParameterCombinationException",
            "Must specify either Statistics or ExtendedStatistics, but not both.",
        )
        .query_code("InvalidParameterCombination"));
    }
    for stat in simple.iter().chain(&extended) {
        if !statistics::known(stat) {
            return Err(invalid(format!(
                "The value {stat} for parameter Statistics is invalid."
            )));
        }
    }
    if (end - start) / period > MAX_POINTS {
        return Err(invalid(format!(
            "You have requested up to {} datapoints, which exceeds the limit of {MAX_POINTS}. You may reduce the datapoints requested by increasing Period, or decreasing the time range.",
            (end - start) / period
        )));
    }
    let unit = input.text("Unit");
    let found = records::find(
        ctx.store,
        namespace,
        name,
        &dimensions(input.value("Dimensions")),
    )
    .map_err(Fault::internal)?;
    let mut datapoints = Vec::new();
    if let Some(found) = found.filter(|f| unit.is_none_or(|u| f.unit.as_deref() == Some(u))) {
        let points = records::points(ctx.store, found.id, start - start % period, end)
            .map_err(Fault::internal)?;
        for bucket in buckets(&points, period) {
            let mut point = json!({
                "Timestamp": bucket.start,
                "Unit": found.unit.as_deref().unwrap_or("None"),
            });
            for stat in &simple {
                point[stat] = json!(bucket.stat(stat));
            }
            if !extended.is_empty() {
                let values: Map<String, Value> = extended
                    .iter()
                    .map(|s| (s.clone(), json!(bucket.stat(s))))
                    .collect();
                point["ExtendedStatistics"] = Value::Object(values);
            }
            datapoints.push(point);
        }
    }
    Ok(json!({ "Label": name, "Datapoints": datapoints }))
}

/// The series a request's queries make, found by ID for metric math.
struct Queries<'a> {
    ctx: &'a Ctx<'a>,
    start: u64,
    end: u64,
    by_id: BTreeMap<String, &'a Map<String, Value>>,
    done: RefCell<BTreeMap<String, Series>>,
    /// IDs being worked out, so an expression can't name itself.
    working: RefCell<BTreeSet<String>>,
}

impl Queries<'_> {
    fn run(&self, id: &str) -> Result<Series, String> {
        if let Some(done) = self.done.borrow().get(id) {
            return Ok(done.clone());
        }
        let query = self
            .by_id
            .get(id)
            .ok_or_else(|| format!("No metric with the ID {id}"))?;
        if !self.working.borrow_mut().insert(id.to_owned()) {
            return Err(format!("The expression for {id} refers to itself"));
        }
        let series = match (
            query.get("MetricStat").and_then(Value::as_object),
            query.get("Expression").and_then(Value::as_str),
        ) {
            (Some(stat), None) => Stat::from(stat)
                .map_err(|f| f.message)?
                .series(self.ctx, self.start, self.end)
                .map_err(|f| f.message)?,
            (None, Some(expression)) => match math::evaluate(expression, self)? {
                Val::Series(series) => series,
                Val::Number(n) => {
                    // A number holds at every time the metrics have.
                    let times: BTreeSet<u64> =
                        self.all().into_iter().flat_map(|s| s.into_keys()).collect();
                    times.into_iter().map(|t| (t, n)).collect()
                }
                Val::Many(_) => {
                    return Err(format!(
                        "The expression for {id} gives several time series; ferrocloud gives one per query"
                    ));
                }
            },
            _ => {
                return Err(format!(
                    "The query {id} must have exactly one of MetricStat and Expression"
                ));
            }
        };
        self.working.borrow_mut().remove(id);
        self.done.borrow_mut().insert(id.to_owned(), series.clone());
        Ok(series)
    }
}

impl Lookup for Queries<'_> {
    fn series(&self, id: &str) -> Result<Series, String> {
        self.run(id)
    }

    fn all(&self) -> Vec<Series> {
        self.by_id
            .iter()
            .filter(|(_, q)| q.contains_key("MetricStat"))
            .filter_map(|(id, _)| self.run(id).ok())
            .collect()
    }
}

/// What a list of queries gives: each returned query's ID, label and
/// series.
pub fn run_queries(
    ctx: &Ctx,
    queries: &[&Map<String, Value>],
    start: u64,
    end: u64,
) -> Result<Vec<(String, String, Series)>, Fault> {
    let mut by_id = BTreeMap::new();
    for query in queries {
        let id = query
            .get("Id")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("MetricDataQueries.member.Id"))?;
        if !id.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(invalid(format!(
                "The value {id} for parameter MetricDataQueries.member.Id is invalid: it must start with a lowercase letter."
            )));
        }
        if by_id.insert(id.to_owned(), *query).is_some() {
            return Err(invalid(format!(
                "The values for parameter id in MetricDataQueries are not unique: {id}."
            )));
        }
    }
    let runner = Queries {
        ctx,
        start,
        end,
        by_id,
        done: RefCell::default(),
        working: RefCell::default(),
    };
    let mut out = Vec::new();
    for query in queries {
        if super::wire::flag(query.get("ReturnData")) == Some(false) {
            continue;
        }
        let id = query.get("Id").and_then(Value::as_str).unwrap_or_default();
        let series = runner.run(id).map_err(invalid)?;
        let label = query
            .get("Label")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                query
                    .get("MetricStat")
                    .and_then(|s| s.get("Metric"))
                    .and_then(|m| m.get("MetricName"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| id.to_owned());
        out.push((id.to_owned(), label, series));
    }
    Ok(out)
}

pub fn data(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let queries = objects(input.value("MetricDataQueries"));
    if queries.is_empty() || queries.len() > 500 {
        return Err(invalid(
            "The parameter MetricDataQueries must hold between 1 and 500 queries.",
        ));
    }
    let (start, end) = window(input)?;
    let newest_first =
        input.text("ScanBy").unwrap_or("TimestampDescending") == "TimestampDescending";
    let most = whole(input.value("MaxDatapoints"))
        .unwrap_or(100_800)
        .max(1) as usize;
    let results: Vec<Value> = run_queries(ctx, &queries, start, end)?
        .into_iter()
        .map(|(id, label, series)| {
            let mut points: Vec<(u64, f64)> =
                series.into_iter().filter(|(t, _)| *t < end).collect();
            if newest_first {
                points.reverse();
            }
            points.truncate(most);
            json!({
                "Id": id,
                "Label": label,
                "Timestamps": points.iter().map(|(t, _)| t).collect::<Vec<_>>(),
                "Values": points.iter().map(|(_, v)| v).collect::<Vec<_>>(),
                "StatusCode": "Complete",
            })
        })
        .collect();
    Ok(json!({ "MetricDataResults": results, "Messages": [] }))
}

pub fn list(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let having: Vec<(String, Option<String>)> = dimensions(input.value("Dimensions"))
        .into_iter()
        .map(|(k, v)| (k, (!v.is_empty()).then_some(v)))
        .collect();
    let since = match input.text("RecentlyActive") {
        Some("PT3H") => Some((ctx.now / 1000).saturating_sub(3 * 3600)),
        Some(other) => {
            return Err(invalid(format!(
                "The value {other} for parameter RecentlyActive is invalid: only PT3H."
            )));
        }
        None => None,
    };
    let all = records::series(
        ctx.store,
        input.text("Namespace"),
        input.text("MetricName"),
        &having,
        since,
    )
    .map_err(Fault::internal)?;
    let start: usize = input
        .text("NextToken")
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    const PAGE: usize = 500;
    let metrics: Vec<Value> = all
        .iter()
        .skip(start)
        .take(PAGE)
        .map(|s| json!({ "Namespace": s.namespace, "MetricName": s.name, "Dimensions": dimensions_json(&s.dimensions) }))
        .collect();
    let mut out = json!({ "Metrics": metrics });
    if start + PAGE < all.len() {
        out["NextToken"] = json!((start + PAGE).to_string());
    }
    Ok(out)
}
