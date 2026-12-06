//! Many items in one request: batches (each item on its own, nothing
//! left unprocessed) and transactions (every condition checked first;
//! all written or none).

use std::collections::BTreeSet;

use serde_json::{Map, Value as Json, json};

use super::input::{self, shown};
use super::items::{self, Plan, read_units};
use super::{Ctx, fault, invalid};
use crate::json_input::Input;
use crate::protocol::Fault;
use crate::tables::evaluate::project;
use crate::tables::records;
use crate::tables::value::item_size;

fn request_items(input: &Input) -> Result<&Map<String, Json>, Fault> {
    input
        .object("RequestItems")
        .filter(|m| !m.is_empty())
        .ok_or_else(|| invalid("1 validation error detected: Value null at 'requestItems' failed to satisfy constraint: Member must have length greater than or equal to 1"))
}

fn duplicates() -> Fault {
    invalid("Provided list of item keys contains duplicates")
}

pub fn batch_get(ctx: &Ctx, input: &Input) -> Result<Json, Fault> {
    let requested = request_items(input)?;
    let total: usize = requested
        .values()
        .map(|t| t.get("Keys").and_then(Json::as_array).map_or(0, Vec::len))
        .sum();
    if total > 100 {
        return Err(invalid(
            "Too many items requested for the BatchGetItem call",
        ));
    }
    let mut responses = Map::new();
    let mut used = Vec::new();
    for (table, request) in requested {
        let request = Input::from_map(request.as_object().cloned().unwrap_or_default());
        let places = input::places(&request)?;
        let projection = input::projection(&request, &places)?;
        input::all_used(&places)?;
        let schema = ctx.table(table)?;
        let mut seen = BTreeSet::new();
        let mut found = Vec::new();
        let mut bytes = 0;
        for key in request.objects("Keys") {
            let key = crate::tables::value::item_from_json(key).map_err(invalid)?;
            let texts = records::exact_key(&schema, &key).map_err(fault)?;
            if !seen.insert(texts.clone()) {
                return Err(duplicates());
            }
            if let Some(item) = records::get(ctx.db, table, &texts.0, &texts.1).map_err(fault)? {
                bytes += item_size(&item);
                let item = match &projection {
                    Some(paths) => project(&item, paths),
                    None => item,
                };
                found.push(shown(&item));
            }
        }
        if let Some(units) = super::capacity(
            input,
            table,
            read_units(bytes, request.flag("ConsistentRead").unwrap_or(false)),
        ) {
            used.push(units);
        }
        responses.insert(table.clone(), Json::Array(found));
    }
    let mut out = json!({ "Responses": responses, "UnprocessedKeys": {} });
    if input
        .text("ReturnConsumedCapacity")
        .is_some_and(|r| r != "NONE")
    {
        out["ConsumedCapacity"] = Json::Array(used);
    }
    Ok(out)
}

pub fn batch_write(ctx: &Ctx, input: &Input) -> Result<Json, Fault> {
    let requested = request_items(input)?;
    let mut plans: Vec<Plan> = Vec::new();
    for (table, writes) in requested {
        let writes = writes
            .as_array()
            .ok_or_else(|| invalid("RequestItems values must be lists"))?;
        let mut seen = BTreeSet::new();
        for write in writes {
            let write = Input::from_map(write.as_object().cloned().unwrap_or_default());
            let plan = match (write.object("PutRequest"), write.object("DeleteRequest")) {
                (Some(put), None) => {
                    let put = Input::from_map(put.clone());
                    items::plan_put(ctx, table, input::item(&put, "Item")?, None)?
                }
                (None, Some(delete)) => {
                    let delete = Input::from_map(delete.clone());
                    items::plan_delete(ctx, table, &input::item(&delete, "Key")?, None)?
                }
                _ => {
                    return Err(invalid(
                        "Supplied AttributeValue has more than one datatypes set, must contain exactly one of PutRequest or DeleteRequest",
                    ));
                }
            };
            if !seen.insert((plan.hash.clone(), plan.range.clone())) {
                return Err(duplicates());
            }
            plans.push(plan);
        }
    }
    if plans.len() > 25 {
        return Err(invalid(
            "Too many items requested for the BatchWriteItem call",
        ));
    }
    for plan in &plans {
        plan.commit(ctx)?;
        ctx.count(
            "ConsumedWriteCapacityUnits",
            &plan.table,
            None,
            plan.units(),
        );
    }
    let mut out = json!({ "UnprocessedItems": {} });
    if input
        .text("ReturnConsumedCapacity")
        .is_some_and(|r| r != "NONE")
    {
        let mut by_table: std::collections::BTreeMap<&str, f64> = Default::default();
        for plan in &plans {
            *by_table.entry(&plan.table).or_default() += plan.units();
        }
        out["ConsumedCapacity"] = by_table
            .into_iter()
            .map(|(table, units)| json!({ "TableName": table, "CapacityUnits": units }))
            .collect();
    }
    Ok(out)
}

fn transact_items(input: &Input) -> Result<Vec<&Map<String, Json>>, Fault> {
    let items = input.objects("TransactItems");
    if items.is_empty() || items.len() > 100 {
        return Err(invalid(
            "1 validation error detected: Value at 'transactItems' failed to satisfy constraint: Member must have length less than or equal to 100 and greater than or equal to 1",
        ));
    }
    Ok(items)
}

pub fn transact_get(ctx: &Ctx, input: &Input) -> Result<Json, Fault> {
    let mut responses = Vec::new();
    for entry in transact_items(input)? {
        let get = entry
            .get("Get")
            .and_then(Json::as_object)
            .ok_or_else(|| invalid("Each TransactItems entry must have a Get"))?;
        let get = Input::from_map(get.clone());
        let table = super::table_name(&get)?;
        let places = input::places(&get)?;
        let projection = input::projection(&get, &places)?;
        input::all_used(&places)?;
        let schema = ctx.table(table)?;
        let (hash, range) =
            records::exact_key(&schema, &input::item(&get, "Key")?).map_err(fault)?;
        let item = records::get(ctx.db, table, &hash, &range).map_err(fault)?;
        responses.push(match item {
            Some(item) => {
                let item = match &projection {
                    Some(paths) => project(&item, paths),
                    None => item,
                };
                json!({ "Item": shown(&item) })
            }
            None => json!({}),
        });
    }
    Ok(json!({ "Responses": responses }))
}

pub fn transact_write(ctx: &Ctx, input: &Input) -> Result<Json, Fault> {
    let mut plans: Vec<(Plan, Input)> = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in transact_items(input)? {
        let (kind, body) = entry
            .iter()
            .find(|(k, _)| ["ConditionCheck", "Put", "Delete", "Update"].contains(&k.as_str()))
            .ok_or_else(|| invalid("Each TransactItems entry must have one of ConditionCheck, Put, Delete or Update"))?;
        let body = Input::from_map(body.as_object().cloned().unwrap_or_default());
        let table = super::table_name(&body)?;
        let places = input::places(&body)?;
        let plan = match kind.as_str() {
            "Put" => {
                let condition = input::condition(&body, &places)?;
                items::plan_put(ctx, table, input::item(&body, "Item")?, condition)?
            }
            "Delete" => {
                let condition = input::condition(&body, &places)?;
                items::plan_delete(ctx, table, &input::item(&body, "Key")?, condition)?
            }
            "Update" => {
                let update = input::update(&body, &places)?;
                if update.is_none() {
                    return Err(invalid(
                        "UpdateExpression is required for an Update in a transaction",
                    ));
                }
                let condition = input::condition(&body, &places)?;
                items::plan_update(
                    ctx,
                    table,
                    &input::item(&body, "Key")?,
                    update.as_ref(),
                    condition,
                )?
            }
            _ => {
                let condition = input::condition(&body, &places)?.ok_or_else(|| {
                    invalid("ConditionExpression is required for a ConditionCheck")
                })?;
                items::plan_check(ctx, table, &input::item(&body, "Key")?, condition)?
            }
        };
        input::all_used(&places)?;
        if !seen.insert((plan.table.clone(), plan.hash.clone(), plan.range.clone())) {
            return Err(invalid(
                "Transaction request cannot include multiple operations on one item",
            ));
        }
        plans.push((plan, body));
    }
    let mut reasons = Vec::new();
    let mut failed = false;
    for (plan, body) in &plans {
        if plan.passes()? {
            reasons.push(json!({ "Code": "None" }));
        } else {
            failed = true;
            let mut reason = json!({ "Code": "ConditionalCheckFailed", "Message": "The conditional request failed" });
            if let (Some(old), Some("ALL_OLD")) =
                (&plan.old, body.text("ReturnValuesOnConditionCheckFailure"))
            {
                reason["Item"] = shown(old);
            }
            reasons.push(reason);
        }
    }
    if failed {
        let codes: Vec<&str> = reasons
            .iter()
            .map(|r| r["Code"].as_str().unwrap_or("None"))
            .collect();
        return Err(Fault::bad_request(
            "TransactionCanceledException",
            format!("Transaction cancelled, please refer cancellation reasons for specific reasons [{}]", codes.join(", ")),
        )
        .with("CancellationReasons", Json::Array(reasons)));
    }
    for (plan, _) in &plans {
        plan.commit(ctx)?;
    }
    Ok(json!({}))
}
