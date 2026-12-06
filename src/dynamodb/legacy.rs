//! The parameters older SDKs and mappers still send: `Expected`,
//! `KeyConditions`, `QueryFilter`, `ScanFilter` and `AttributeUpdates`,
//! turned into the same trees the expressions are parsed into.

use serde_json::{Map, Value as Json};

use super::invalid;
use crate::protocol::Fault;
use crate::tables::expression::{
    Comparison, Condition, Operand, SetOperand, SetValue, Step, Update,
};
use crate::tables::value::Value;

fn values(entry: &Map<String, Json>) -> Result<Vec<Value>, Fault> {
    entry
        .get("AttributeValueList")
        .and_then(Json::as_array)
        .map(|list| {
            list.iter()
                .map(|v| {
                    Value::from_json(v).map_err(|e| {
                        invalid(format!("One or more parameter values were invalid: {e}"))
                    })
                })
                .collect()
        })
        .unwrap_or(Ok(Vec::new()))
}

/// One attribute's `ComparisonOperator` and `AttributeValueList`.
fn compared(name: &str, entry: &Map<String, Json>) -> Result<Condition, Fault> {
    let operator = entry
        .get("ComparisonOperator")
        .and_then(Json::as_str)
        .ok_or_else(|| invalid("ComparisonOperator is required"))?;
    let path = || Operand::Path(vec![Step::Name(name.to_owned())]);
    let list = values(entry)?;
    let wants = |n: usize| -> Result<(), Fault> {
        if list.len() != n {
            return Err(invalid(format!(
                "One or more parameter values were invalid: Invalid number of argument(s) for the {operator} ComparisonOperator"
            )));
        }
        Ok(())
    };
    let one = |list: &[Value]| Operand::Value(list[0].clone());
    let compare = |c: Comparison| -> Result<Condition, Fault> {
        wants(1)?;
        Ok(Condition::Compare(path(), c, one(&list)))
    };
    Ok(match operator {
        "EQ" => compare(Comparison::Equal)?,
        "NE" => compare(Comparison::NotEqual)?,
        "LT" => compare(Comparison::Less)?,
        "LE" => compare(Comparison::LessOrEqual)?,
        "GT" => compare(Comparison::Greater)?,
        "GE" => compare(Comparison::GreaterOrEqual)?,
        "NOT_NULL" => {
            wants(0)?;
            Condition::Exists(vec![Step::Name(name.to_owned())])
        }
        "NULL" => {
            wants(0)?;
            Condition::NotExists(vec![Step::Name(name.to_owned())])
        }
        "CONTAINS" => {
            wants(1)?;
            Condition::Contains(path(), one(&list))
        }
        "NOT_CONTAINS" => {
            wants(1)?;
            Condition::Not(Box::new(Condition::Contains(path(), one(&list))))
        }
        "BEGINS_WITH" => {
            wants(1)?;
            Condition::BeginsWith(path(), one(&list))
        }
        "IN" => {
            if list.is_empty() {
                return Err(invalid(
                    "One or more parameter values were invalid: Invalid number of argument(s) for the IN ComparisonOperator",
                ));
            }
            Condition::In(path(), list.iter().cloned().map(Operand::Value).collect())
        }
        "BETWEEN" => {
            wants(2)?;
            Condition::Between(
                path(),
                Operand::Value(list[0].clone()),
                Operand::Value(list[1].clone()),
            )
        }
        other => return Err(invalid(format!("Unsupported ComparisonOperator: {other}"))),
    })
}

/// The conditions joined by `ConditionalOperator` (`AND` unless `OR`).
fn joined(conditions: Vec<Condition>, operator: Option<&str>) -> Result<Condition, Fault> {
    let or = match operator {
        None | Some("AND") => false,
        Some("OR") => true,
        Some(other) => return Err(invalid(format!("Unsupported ConditionalOperator: {other}"))),
    };
    conditions
        .into_iter()
        .reduce(|a, b| {
            if or {
                Condition::Or(Box::new(a), Box::new(b))
            } else {
                Condition::And(Box::new(a), Box::new(b))
            }
        })
        .ok_or_else(|| invalid("The condition must name at least one attribute"))
}

/// `KeyConditions`, `QueryFilter` and `ScanFilter`.
pub fn filter(map: &Map<String, Json>, operator: Option<&str>) -> Result<Condition, Fault> {
    let conditions = map
        .iter()
        .map(|(name, entry)| {
            let entry = entry
                .as_object()
                .ok_or_else(|| invalid(format!("{name} must be an object")))?;
            compared(name, entry)
        })
        .collect::<Result<Vec<_>, _>>()?;
    joined(conditions, operator)
}

/// `Expected`: each attribute `{Exists: false}`, `{Value: …}`, or with a
/// comparison operator.
pub fn expected(map: &Map<String, Json>, operator: Option<&str>) -> Result<Condition, Fault> {
    let conditions = map
        .iter()
        .map(|(name, entry)| {
            let entry = entry.as_object().ok_or_else(|| invalid(format!("{name} must be an object")))?;
            if entry.contains_key("ComparisonOperator") {
                return compared(name, entry);
            }
            let path = vec![Step::Name(name.clone())];
            let exists = entry.get("Exists").and_then(Json::as_bool).unwrap_or(true);
            match (entry.get("Value"), exists) {
                (Some(value), true) => {
                    let value = Value::from_json(value).map_err(invalid)?;
                    Ok(Condition::Compare(Operand::Path(path), Comparison::Equal, Operand::Value(value)))
                }
                (None, false) => Ok(Condition::NotExists(path)),
                (Some(_), false) => Err(invalid(
                    "One or more parameter values were invalid: Value cannot be used when Exists is false",
                )),
                (None, true) => Err(invalid(
                    "One or more parameter values were invalid: Value must be provided when Exists is true",
                )),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    joined(conditions, operator)
}

/// `AttributeUpdates`: each attribute with an `Action` (`PUT` unless
/// `ADD` or `DELETE`) and a `Value`.
pub fn attribute_updates(map: &Map<String, Json>) -> Result<Update, Fault> {
    let mut update = Update::default();
    for (name, entry) in map {
        let entry = entry
            .as_object()
            .ok_or_else(|| invalid(format!("{name} must be an object")))?;
        let path = vec![Step::Name(name.clone())];
        let value = entry
            .get("Value")
            .map(|v| Value::from_json(v).map_err(invalid))
            .transpose()?;
        match (
            entry.get("Action").and_then(Json::as_str).unwrap_or("PUT"),
            value,
        ) {
            ("PUT", Some(value)) => update
                .set
                .push((path, SetValue::Plain(SetOperand::Value(value)))),
            ("ADD", Some(value)) => update.add.push((path, value)),
            ("DELETE", Some(value)) => update.delete.push((path, value)),
            ("DELETE", None) => update.remove.push(path),
            (action, _) => {
                return Err(invalid(format!(
                    "One or more parameter values were invalid: Only DELETE action is allowed when no attribute value is specified; action: {action}"
                )));
            }
        }
    }
    Ok(update)
}

#[cfg(test)]
mod tests {
    use crate::tables::evaluate::holds;
    use crate::tables::value::item_from_json;
    use serde_json::json;

    #[test]
    fn reads_older_conditions() {
        let item = item_from_json(
            json!({"a": {"N": "5"}, "s": {"S": "hello"}})
                .as_object()
                .unwrap(),
        )
        .unwrap();
        let expected = json!({"a": {"Value": {"N": "5"}}, "b": {"Exists": false}});
        let c = super::expected(expected.as_object().unwrap(), None).unwrap();
        assert!(holds(&c, &item).unwrap());
        let filter = json!({
            "a": {"ComparisonOperator": "BETWEEN", "AttributeValueList": [{"N": "1"}, {"N": "9"}]},
            "s": {"ComparisonOperator": "BEGINS_WITH", "AttributeValueList": [{"S": "x"}]},
        });
        let and = super::filter(filter.as_object().unwrap(), None).unwrap();
        assert!(!holds(&and, &item).unwrap());
        let or = super::filter(filter.as_object().unwrap(), Some("OR")).unwrap();
        assert!(holds(&or, &item).unwrap());
    }
}
