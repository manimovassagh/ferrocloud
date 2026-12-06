//! An item's values, and their typed JSON: one key naming the type
//! (`S`, `N`, `B`, `BOOL`, `NULL`, `M`, `L`, `SS`, `NS`, `BS`) and the
//! value. Items are stored in this form, so the API's own form needs no
//! second translation.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value as Json, json};

use super::number::Number;
use crate::base64;

/// An item: its attributes by name.
pub type Item = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    S(String),
    N(Number),
    B(Vec<u8>),
    Bool(bool),
    Null,
    M(Item),
    L(Vec<Value>),
    Ss(BTreeSet<String>),
    Ns(BTreeSet<Number>),
    Bs(BTreeSet<Vec<u8>>),
}

impl Value {
    /// The type's letters: `S`, `NS`, `BOOL`…
    pub fn kind(&self) -> &'static str {
        match self {
            Value::S(_) => "S",
            Value::N(_) => "N",
            Value::B(_) => "B",
            Value::Bool(_) => "BOOL",
            Value::Null => "NULL",
            Value::M(_) => "M",
            Value::L(_) => "L",
            Value::Ss(_) => "SS",
            Value::Ns(_) => "NS",
            Value::Bs(_) => "BS",
        }
    }

    /// Reads a typed JSON value; the error says what's wrong with it.
    pub fn from_json(json: &Json) -> Result<Value, String> {
        let object = json
            .as_object()
            .filter(|o| o.len() == 1)
            .ok_or("Supplied AttributeValue has more than one datatypes set, must contain exactly one of the supported datatypes")?;
        let (kind, inner) = object.iter().next().ok_or("empty AttributeValue")?;
        let text = || inner.as_str().ok_or(format!("{kind} must be a string"));
        let list = || inner.as_array().ok_or(format!("{kind} must be a list"));
        let number = |text: &str| {
            Number::parse(text).ok_or_else(|| {
                format!("A value provided cannot be converted into a number: {text}")
            })
        };
        let bytes = |text: &str| base64::decode(text).ok_or("B must be base64".to_owned());
        let value = match kind.as_str() {
            "S" => Value::S(text()?.to_owned()),
            "N" => Value::N(number(text()?)?),
            "B" => Value::B(bytes(text()?)?),
            "BOOL" => Value::Bool(inner.as_bool().ok_or("BOOL must be true or false")?),
            "NULL" => {
                if inner.as_bool() != Some(true) {
                    return Err("Null attribute value types must have the value of true".into());
                }
                Value::Null
            }
            "M" => Value::M(item_from_json(
                inner.as_object().ok_or("M must be an object")?,
            )?),
            "L" => Value::L(
                list()?
                    .iter()
                    .map(Value::from_json)
                    .collect::<Result<_, _>>()?,
            ),
            "SS" | "NS" | "BS" => {
                let texts: Vec<&str> = list()?
                    .iter()
                    .map(|v| v.as_str().ok_or(format!("{kind} must hold strings")))
                    .collect::<Result<_, _>>()?;
                if texts.is_empty() {
                    return Err("One or more parameter values were invalid: An string set  may not be empty".into());
                }
                let duplicate = || format!("Input collection {texts:?} contains duplicates.");
                match kind.as_str() {
                    "SS" => {
                        let set: BTreeSet<String> = texts.iter().map(|t| (*t).to_owned()).collect();
                        if set.len() != texts.len() {
                            return Err(duplicate());
                        }
                        Value::Ss(set)
                    }
                    "NS" => {
                        let set = texts
                            .iter()
                            .map(|t| number(t))
                            .collect::<Result<BTreeSet<_>, _>>()?;
                        if set.len() != texts.len() {
                            return Err(duplicate());
                        }
                        Value::Ns(set)
                    }
                    _ => {
                        let set = texts
                            .iter()
                            .map(|t| bytes(t))
                            .collect::<Result<BTreeSet<_>, _>>()?;
                        if set.len() != texts.len() {
                            return Err(duplicate());
                        }
                        Value::Bs(set)
                    }
                }
            }
            other => {
                return Err(format!(
                    "Supplied AttributeValue has an unknown datatype: {other}"
                ));
            }
        };
        Ok(value)
    }

    pub fn to_json(&self) -> Json {
        match self {
            Value::S(s) => json!({ "S": s }),
            Value::N(n) => json!({ "N": n.to_string() }),
            Value::B(b) => json!({ "B": base64::encode(b) }),
            Value::Bool(b) => json!({ "BOOL": b }),
            Value::Null => json!({ "NULL": true }),
            Value::M(item) => json!({ "M": item_to_json(item) }),
            Value::L(list) => json!({ "L": list.iter().map(Value::to_json).collect::<Vec<_>>() }),
            Value::Ss(set) => json!({ "SS": set }),
            Value::Ns(set) => {
                json!({ "NS": set.iter().map(Number::to_string).collect::<Vec<_>>() })
            }
            Value::Bs(set) => {
                json!({ "BS": set.iter().map(|b| base64::encode(b)).collect::<Vec<_>>() })
            }
        }
    }

    /// Its size in bytes, as an item's size is counted.
    pub fn size(&self) -> usize {
        match self {
            Value::S(s) => s.len(),
            Value::N(n) => n.size(),
            Value::B(b) => b.len(),
            Value::Bool(_) | Value::Null => 1,
            Value::M(item) => {
                3 + item
                    .iter()
                    .map(|(k, v)| k.len() + v.size() + 1)
                    .sum::<usize>()
            }
            Value::L(list) => 3 + list.iter().map(|v| v.size() + 1).sum::<usize>(),
            Value::Ss(set) => set.iter().map(String::len).sum(),
            Value::Ns(set) => set.iter().map(Number::size).sum(),
            Value::Bs(set) => set.iter().map(Vec::len).sum(),
        }
    }

    /// The order of two values of the same scalar type (`S`, `N` or `B`);
    /// None for anything else, which can't be ordered.
    pub fn order(&self, other: &Value) -> Option<Ordering> {
        match (self, other) {
            (Value::S(a), Value::S(b)) => Some(a.as_bytes().cmp(b.as_bytes())),
            (Value::N(a), Value::N(b)) => Some(a.cmp(b)),
            (Value::B(a), Value::B(b)) => Some(a.cmp(b)),
            _ => None,
        }
    }

    /// The text a key value is stored under, which keeps equal values
    /// equal: `S…`, `N…` or `B…`. None for types a key can't have.
    pub fn key_text(&self) -> Option<String> {
        match self {
            Value::S(s) => Some(format!("S{s}")),
            Value::N(n) => Some(format!("N{n}")),
            Value::B(b) => Some(format!("B{}", base64::encode(b))),
            _ => None,
        }
    }

    /// A value kept and given back as a short text, for the console.
    pub fn brief(&self) -> String {
        match self {
            Value::S(s) => s.clone(),
            Value::N(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null => "null".into(),
            Value::B(b) => format!("{} bytes", b.len()),
            other => other.to_json().to_string(),
        }
    }
}

pub fn item_from_json(object: &Map<String, Json>) -> Result<Item, String> {
    object
        .iter()
        .map(|(k, v)| Ok((k.clone(), Value::from_json(v)?)))
        .collect()
}

pub fn item_to_json(item: &Item) -> Json {
    Json::Object(item.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
}

/// An item's size in bytes: names and values.
pub fn item_size(item: &Item) -> usize {
    item.iter().map(|(k, v)| k.len() + v.size()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_typed_json() {
        let given = json!({
            "name": {"S": "Ada"},
            "age": {"N": "36.0"},
            "tags": {"SS": ["b", "a"]},
            "nested": {"M": {"list": {"L": [{"BOOL": true}, {"NULL": true}]}}},
        });
        let item = item_from_json(given.as_object().unwrap()).unwrap();
        let back = item_to_json(&item);
        assert_eq!(back["age"], json!({"N": "36"}));
        assert_eq!(back["tags"], json!({"SS": ["a", "b"]}));
        assert_eq!(back["nested"], given["nested"]);
    }

    #[test]
    fn refuses_what_the_api_refuses() {
        for bad in [
            json!({"S": "a", "N": "1"}),
            json!({"N": "x"}),
            json!({"SS": []}),
            json!({"SS": ["a", "a"]}),
            json!({"NULL": false}),
            json!({"X": "1"}),
        ] {
            assert!(Value::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn orders_only_like_scalars() {
        let n = |t: &str| Value::N(Number::parse(t).unwrap());
        assert_eq!(n("10").order(&n("9")), Some(Ordering::Greater));
        assert_eq!(Value::S("a".into()).order(&n("1")), None);
        assert_eq!(n("1.0").key_text(), n("1").key_text());
    }
}
