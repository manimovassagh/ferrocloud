//! Reading a request's items, keys, placeholders and expressions. Each
//! expression may instead come in the older parameters (`Expected`,
//! `AttributesToGet`…), which `legacy.rs` turns into the same trees.

use std::collections::HashMap;

use serde_json::Value as Json;

use super::{invalid, legacy};
use crate::json_input::Input;
use crate::protocol::Fault;
use crate::tables::expression::{self, Condition, Path, Placeholders, Step, Update};
use crate::tables::value::{Item, Value, item_from_json};

/// An item in an object field: `Item`, `Key`, `ExclusiveStartKey`.
pub fn item(input: &Input, field: &str) -> Result<Item, Fault> {
    let object = input
        .object(field)
        .ok_or_else(|| invalid(format!("1 validation error detected: Value null at '{}' failed to satisfy constraint: Member must not be null", lower_first(field))))?;
    item_from_json(object)
        .map_err(|e| invalid(format!("One or more parameter values were invalid: {e}")))
}

pub fn optional_item(input: &Input, field: &str) -> Result<Option<Item>, Fault> {
    match input.object(field) {
        None => Ok(None),
        Some(_) => item(input, field).map(Some),
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `ExpressionAttributeNames` and `ExpressionAttributeValues`.
pub fn places(input: &Input) -> Result<Placeholders, Fault> {
    let mut names = HashMap::new();
    if let Some(object) = input.object("ExpressionAttributeNames") {
        if object.is_empty() {
            return Err(invalid("ExpressionAttributeNames must not be empty"));
        }
        for (k, v) in object {
            let name = v.as_str().ok_or_else(|| {
                invalid(format!(
                    "ExpressionAttributeNames contains invalid value for key {k}"
                ))
            })?;
            names.insert(k.clone(), name.to_owned());
        }
    }
    let mut values = HashMap::new();
    if let Some(object) = input.object("ExpressionAttributeValues") {
        if object.is_empty() {
            return Err(invalid("ExpressionAttributeValues must not be empty"));
        }
        for (k, v) in object {
            let value = Value::from_json(v).map_err(|e| {
                invalid(format!(
                    "ExpressionAttributeValues contains invalid value: {e} for key {k}"
                ))
            })?;
            values.insert(k.clone(), value);
        }
    }
    Ok(Placeholders::new(names, values))
}

/// Refuses expressions and their older parameters in one request.
fn not_both(input: &Input, expression: &str, older: &[&str]) -> Result<(), Fault> {
    let used: Vec<&str> = older
        .iter()
        .copied()
        .filter(|f| input.value(f).is_some())
        .collect();
    if input.value(expression).is_some() && !used.is_empty() {
        return Err(invalid(format!(
            "Can not use both expression and non-expression parameters in the same request: Non-expression parameters: {{{}}} Expression parameters: {{{expression}}}",
            used.join(", ")
        )));
    }
    Ok(())
}

fn parsed<T>(result: Result<T, String>, which: &str) -> Result<T, Fault> {
    result.map_err(|e| {
        if e.starts_with("Invalid ")
            || e.starts_with("An expression")
            || e.starts_with("Value provided")
        {
            invalid(e)
        } else {
            invalid(format!("Invalid {which}: {e}"))
        }
    })
}

/// A write's condition: `ConditionExpression`, or the older `Expected`.
pub fn condition(input: &Input, places: &Placeholders) -> Result<Option<Condition>, Fault> {
    not_both(input, "ConditionExpression", &["Expected"])?;
    if let Some(text) = input.text("ConditionExpression") {
        return parsed(expression::condition(text, places), "ConditionExpression").map(Some);
    }
    match input.object("Expected") {
        Some(expected) => legacy::expected(expected, input.text("ConditionalOperator")).map(Some),
        None => Ok(None),
    }
}

/// A read's filter: `FilterExpression`, or the older `QueryFilter` or
/// `ScanFilter`.
pub fn filter(
    input: &Input,
    places: &Placeholders,
    older: &str,
) -> Result<Option<Condition>, Fault> {
    not_both(input, "FilterExpression", &[older])?;
    if let Some(text) = input.text("FilterExpression") {
        return parsed(expression::condition(text, places), "FilterExpression").map(Some);
    }
    match input.object(older) {
        Some(filter) => legacy::filter(filter, input.text("ConditionalOperator")).map(Some),
        None => Ok(None),
    }
}

/// What to give back of each item: `ProjectionExpression`, or the older
/// `AttributesToGet`.
pub fn projection(input: &Input, places: &Placeholders) -> Result<Option<Vec<Path>>, Fault> {
    not_both(input, "ProjectionExpression", &["AttributesToGet"])?;
    if let Some(text) = input.text("ProjectionExpression") {
        return parsed(expression::projection(text, places), "ProjectionExpression").map(Some);
    }
    let names = input.texts("AttributesToGet");
    if names.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        names.into_iter().map(|n| vec![Step::Name(n)]).collect(),
    ))
}

/// An update: `UpdateExpression`, or the older `AttributeUpdates`.
pub fn update(input: &Input, places: &Placeholders) -> Result<Option<Update>, Fault> {
    not_both(input, "UpdateExpression", &["AttributeUpdates"])?;
    if let Some(text) = input.text("UpdateExpression") {
        return parsed(expression::update(text, places), "UpdateExpression").map(Some);
    }
    match input.object("AttributeUpdates") {
        Some(updates) => legacy::attribute_updates(updates).map(Some),
        None => Ok(None),
    }
}

/// Errors on placeholders no expression used.
pub fn all_used(places: &Placeholders) -> Result<(), Fault> {
    places.check_all_used().map_err(invalid)
}

/// `ReturnValues`, checked against what the operation allows.
pub fn return_values<'a>(input: &'a Input, allowed: &[&str]) -> Result<&'a str, Fault> {
    let value = input.text("ReturnValues").unwrap_or("NONE");
    if !allowed.contains(&value) {
        return Err(invalid(format!(
            "ReturnValues can only be {} on this operation",
            allowed.join(" or ")
        )));
    }
    Ok(value)
}

/// An item as the API gives it back.
pub fn shown(item: &Item) -> Json {
    crate::tables::value::item_to_json(item)
}
