//! CloudWatch in its three protocols. Today's SDKs send CBOR (Smithy's
//! RPC v2), some JSON 1.0, older ones and Terraform the query protocol.
//! Each request is read into one JSON input, and each reply written
//! back from one JSON value, so the operations are written once.
//!
//! The query protocol sends every value as text, so the readers here
//! take numbers, flags and times either way.

use serde_json::{Map, Value, json};

use crate::clock;
use crate::json_input::Input;
use crate::protocol::{Fault, Protocol, Reply, xml_escape};
use crate::service::Call;

/// The query protocol's XML namespace for CloudWatch.
const NAMESPACE: &str = "http://monitoring.amazonaws.com/doc/2010-08-01/";

/// The fields that hold times, written as times in CBOR and XML.
pub const TIMES: &[&str] = &[
    "Timestamp",
    "Timestamps",
    "StateUpdatedTimestamp",
    "StateTransitionedTimestamp",
    "AlarmConfigurationUpdatedTimestamp",
    "LastModified",
];

/// The request's fields, whichever protocol it came in.
pub fn input(call: &Call) -> Result<Input, Fault> {
    let bad = |what: &str| {
        Fault::bad_request(
            "SerializationException",
            format!("the request body isn't {what}"),
        )
    };
    match call.route.protocol {
        Protocol::Cbor => match crate::cbor::decode(&call.body) {
            Ok(Value::Object(map)) => Ok(Input::from_map(map)),
            _ => Err(bad("a CBOR map")),
        },
        Protocol::Query => Ok(Input::from_map(form(&crate::query::Params::of(call)))),
        _ => Input::of(call),
    }
}

/// Form fields (`MetricData.member.1.Dimensions.member.2.Name=…`) as the
/// JSON the other protocols send.
fn form(params: &crate::query::Params) -> Map<String, Value> {
    let mut root = Value::Object(Map::new());
    for (key, value) in params.pairs() {
        if key == "Action" || key == "Version" {
            continue;
        }
        let parts: Vec<&str> = key.split('.').collect();
        let mut node = &mut root;
        let mut i = 0;
        while i < parts.len() {
            // `member.N` is the Nth element of a list, kept under `[N]`
            // until the end, when such objects become lists.
            let step = if parts[i] == "member" && i + 1 < parts.len() {
                i += 1;
                format!("[{:010}]", parts[i].parse::<u64>().unwrap_or(0))
            } else {
                parts[i].to_owned()
            };
            let last = i + 1 == parts.len();
            let object = match node {
                Value::Object(object) => object,
                other => {
                    *other = Value::Object(Map::new());
                    let Value::Object(object) = other else {
                        unreachable!()
                    };
                    object
                }
            };
            node = object.entry(step).or_insert(if last {
                Value::String(value.clone())
            } else {
                Value::Object(Map::new())
            });
            i += 1;
        }
    }
    match lists(root) {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn lists(value: Value) -> Value {
    match value {
        Value::Object(map) if !map.is_empty() && map.keys().all(|k| k.starts_with('[')) => {
            // The keys sort in order: they're zero-padded.
            Value::Array(map.into_iter().map(|(_, v)| lists(v)).collect())
        }
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, lists(v))).collect()),
        other => other,
    }
}

/// The reply in the request's protocol.
pub fn reply(protocol: Protocol, operation: &str, result: &Value, request_id: &str) -> Reply {
    match protocol {
        Protocol::Cbor => Reply::ok(Protocol::Cbor, crate::cbor::encode(result, TIMES)),
        Protocol::Query => {
            let empty = result.as_object().is_none_or(Map::is_empty);
            if empty {
                crate::query::empty_reply(operation, NAMESPACE, request_id)
            } else {
                let mut xml = String::new();
                if let Value::Object(map) = result {
                    for (key, value) in map {
                        element(&mut xml, key, value, TIMES.contains(&key.as_str()));
                    }
                }
                crate::query::reply(operation, NAMESPACE, &xml, request_id)
            }
        }
        _ => Reply::ok(protocol, result.to_string()),
    }
}

fn element(xml: &mut String, name: &str, value: &Value, time: bool) {
    xml.push('<');
    xml.push_str(name);
    xml.push('>');
    match value {
        Value::Null => {}
        Value::Bool(b) => xml.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) if time => {
            let ms = (n.as_f64().unwrap_or(0.0) * 1000.0) as u64;
            xml.push_str(&clock::iso8601_millis(ms));
        }
        Value::Number(n) => xml.push_str(&n.to_string()),
        Value::String(s) => xml.push_str(&xml_escape(s)),
        Value::Array(list) => {
            for item in list {
                element(xml, "member", item, time);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                element(xml, key, item, TIMES.contains(&key.as_str()));
            }
        }
    }
    xml.push_str("</");
    xml.push_str(name);
    xml.push('>');
}

/// A number, sent as one or as text.
pub fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A whole number, sent as one or as text.
pub fn whole(value: Option<&Value>) -> Option<i64> {
    number(value).filter(|n| n.fract() == 0.0).map(|n| n as i64)
}

/// A flag, sent as one or as `true`/`false`.
pub fn flag(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// A time in seconds since 1970: a number of seconds, or ISO 8601 text.
pub fn time(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            if let Ok(seconds) = s.parse::<f64>() {
                return Some(seconds);
            }
            let text = s
                .trim()
                .trim_end_matches("+00:00")
                .trim_end_matches("+0000");
            let whole = clock::parse_date(text)? as f64;
            let fraction = text
                .split_once('.')
                .map(|(_, f)| f.trim_end_matches('Z'))
                .and_then(|f| format!("0.{f}").parse::<f64>().ok())
                .unwrap_or(0.0);
            Some(whole + fraction)
        }
        _ => None,
    }
}

/// A list of objects.
pub fn objects(value: Option<&Value>) -> Vec<&Map<String, Value>> {
    value
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

/// A list of texts.
pub fn texts(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// `Dimensions` as pairs; a dimension without a value has an empty one.
pub fn dimensions(value: Option<&Value>) -> Vec<(String, String)> {
    objects(value)
        .into_iter()
        .map(|d| {
            let text = |k: &str| {
                d.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            (text("Name"), text("Value"))
        })
        .collect()
}

pub fn dimensions_json(dimensions: &[(String, String)]) -> Value {
    Value::Array(
        dimensions
            .iter()
            .map(|(k, v)| json!({ "Name": k, "Value": v }))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_form_lists_as_json() {
        let params = crate::query::Params::parse(
            "Action=PutMetricData&Namespace=App&MetricData.member.1.MetricName=Hits\
             &MetricData.member.1.Value=3&MetricData.member.1.Dimensions.member.1.Name=Page\
             &MetricData.member.1.Dimensions.member.1.Value=home&MetricData.member.2.MetricName=Misses\
             &MetricData.member.10.MetricName=Tenth&AlarmActions=",
        );
        let input = Value::Object(form(&params));
        assert_eq!(input["Namespace"], "App");
        assert_eq!(input["MetricData"][0]["Dimensions"][0]["Value"], "home");
        assert_eq!(input["MetricData"][1]["MetricName"], "Misses");
        assert_eq!(input["MetricData"][2]["MetricName"], "Tenth");
        assert_eq!(input["AlarmActions"], "");
        assert!(input.get("Action").is_none());
    }

    #[test]
    fn writes_xml_with_members_and_times() {
        let mut xml = String::new();
        element(
            &mut xml,
            "Datapoints",
            &json!([{"Timestamp": 1.5, "Sum": 2.0}]),
            false,
        );
        assert_eq!(
            xml,
            "<Datapoints><member><Timestamp>1970-01-01T00:00:01.500Z</Timestamp><Sum>2.0</Sum></member></Datapoints>"
        );
    }

    #[test]
    fn reads_times_either_way() {
        assert_eq!(time(Some(&json!(1.5))), Some(1.5));
        assert_eq!(time(Some(&json!("1970-01-01T00:01:00Z"))), Some(60.0));
        assert_eq!(time(Some(&json!("1970-01-01T00:01:00.250Z"))), Some(60.25));
        assert_eq!(time(Some(&json!("1970-01-01T00:01:00+00:00"))), Some(60.0));
    }
}
