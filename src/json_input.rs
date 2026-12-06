//! A JSON-protocol request's fields, read the way each service needs them
//! (Secrets Manager, Parameter Store, and those after them).

use serde_json::{Map, Value};

use crate::protocol::Fault;
use crate::service::Call;

pub struct Input(Map<String, Value>);

impl Input {
    /// The body's object; an empty body is an empty object.
    pub fn of(call: &Call) -> Result<Self, Fault> {
        if call.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Self(Map::new()));
        }
        match serde_json::from_slice(&call.body) {
            Ok(Value::Object(map)) => Ok(Self(map)),
            _ => Err(Fault::bad_request(
                "SerializationException",
                "the request body isn't a JSON object",
            )),
        }
    }

    /// The fields of an object inside a request, read the same way.
    pub fn from_map(map: Map<String, Value>) -> Self {
        Self(map)
    }

    /// An object field.
    pub fn object(&self, name: &str) -> Option<&Map<String, Value>> {
        self.value(name).and_then(Value::as_object)
    }

    /// No fields at all: every default.
    pub fn empty() -> Self {
        Self(Map::new())
    }

    #[cfg(test)]
    pub fn from(value: Value) -> Self {
        match value {
            Value::Object(map) => Self(map),
            _ => Self(Map::new()),
        }
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|v| !v.is_null())
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.value(name).and_then(Value::as_str)
    }

    /// A field that must be there, or a `ValidationException`-style error
    /// with `code`.
    pub fn required(&self, name: &str, code: &str) -> Result<&str, Fault> {
        self.text(name)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| Fault::bad_request(code, format!("{name} is required")))
    }

    pub fn number(&self, name: &str) -> Option<i64> {
        self.value(name).and_then(Value::as_i64)
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.value(name).and_then(Value::as_bool)
    }

    /// A list of texts; missing is empty.
    pub fn texts(&self, name: &str) -> Vec<String> {
        self.value(name)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A list of objects; missing is empty.
    pub fn objects(&self, name: &str) -> Vec<&Map<String, Value>> {
        self.value(name)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_object).collect())
            .unwrap_or_default()
    }
}

/// `Tags` as AWS's JSON APIs send them, `[{"Key": …, "Value": …}]`, as
/// pairs.
pub fn tags(items: &[&Map<String, Value>]) -> Vec<(String, String)> {
    items
        .iter()
        .filter_map(|tag| {
            let key = tag.get("Key")?.as_str()?;
            let value = tag.get("Value").and_then(Value::as_str).unwrap_or("");
            Some((key.to_owned(), value.to_owned()))
        })
        .collect()
}

/// Seconds since 1970, with milliseconds, as JSON APIs give times.
pub fn epoch(ms: u64) -> Value {
    serde_json::json!(ms as f64 / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_fields() {
        let input = Input::from(json!({
            "Name": "db",
            "Size": 3,
            "On": true,
            "Keys": ["a", "b"],
            "Tags": [{"Key": "team", "Value": "web"}, {"Key": "x"}],
            "Gone": null,
        }));
        assert_eq!(input.text("Name"), Some("db"));
        assert_eq!(input.number("Size"), Some(3));
        assert_eq!(input.flag("On"), Some(true));
        assert_eq!(input.texts("Keys"), ["a", "b"]);
        assert!(input.value("Gone").is_none());
        assert!(input.required("Missing", "ValidationException").is_err());
        assert_eq!(
            tags(&input.objects("Tags")),
            [("team".into(), "web".into()), ("x".into(), String::new())]
        );
        assert_eq!(epoch(1500), json!(1.5));
    }
}
