//! One item at a time: put, get, update, delete. Each write is first
//! worked out as a [`Plan`] (the item before, the item after, and the
//! condition), so transactions can check every condition before writing
//! anything.

use serde_json::{Value, json};

use super::input::{self, shown};
use super::{Ctx, capacity, fault, table_name};
use crate::json_input::Input;
use crate::protocol::Fault;
use crate::tables::evaluate::{apply, holds, project};
use crate::tables::expression::{Condition, Update};
use crate::tables::records::{self, Schema};
use crate::tables::value::{Item, item_size};

/// What a write does to its item.
pub enum Change {
    Put(Item),
    Delete,
    /// A condition check: nothing is written.
    Nothing,
}

/// One write, worked out before anything is written.
pub struct Plan {
    pub table: String,
    pub schema: Schema,
    pub hash: String,
    pub range: String,
    pub old: Option<Item>,
    pub change: Change,
    pub condition: Option<Condition>,
}

impl Plan {
    /// Whether the condition holds for the item as it is.
    pub fn passes(&self) -> Result<bool, Fault> {
        match &self.condition {
            None => Ok(true),
            Some(condition) => {
                holds(condition, self.old.as_ref().unwrap_or(&Item::new())).map_err(super::invalid)
            }
        }
    }

    pub fn commit(&self, ctx: &Ctx) -> Result<(), Fault> {
        match &self.change {
            Change::Put(item) => {
                records::put(ctx.db, &self.table, &self.schema, item).map_err(fault)
            }
            Change::Delete => {
                records::delete(ctx.db, &self.table, &self.hash, &self.range).map_err(fault)
            }
            Change::Nothing => Ok(()),
        }
    }

    /// The capacity units the write uses: one per KB, at least one.
    pub fn units(&self) -> f64 {
        let size = |item: Option<&Item>| item.map(item_size).unwrap_or(0);
        let new = match &self.change {
            Change::Put(item) => size(Some(item)),
            _ => 0,
        };
        (size(self.old.as_ref()).max(new).div_ceil(1024)).max(1) as f64
    }

    fn new_item(&self) -> Option<&Item> {
        match &self.change {
            Change::Put(item) => Some(item),
            _ => None,
        }
    }
}

/// The error a failed condition gives, with the item when asked for it.
pub fn failed(plan: &Plan, input: &Input) -> Fault {
    let fault = Fault::bad_request(
        "ConditionalCheckFailedException",
        "The conditional request failed",
    );
    match (&plan.old, input.text("ReturnValuesOnConditionCheckFailure")) {
        (Some(old), Some("ALL_OLD")) => fault.with("Item", shown(old)),
        _ => fault,
    }
}

fn existing(ctx: &Ctx, table: &str, hash: &str, range: &str) -> Result<Option<Item>, Fault> {
    records::get(ctx.db, table, hash, range).map_err(fault)
}

pub fn plan_put(
    ctx: &Ctx,
    table: &str,
    item: Item,
    condition: Option<Condition>,
) -> Result<Plan, Fault> {
    let schema = ctx.table(table)?;
    let (hash, range) = records::check(&schema, &item).map_err(fault)?;
    let old = existing(ctx, table, &hash, &range)?;
    Ok(Plan {
        table: table.to_owned(),
        schema,
        hash,
        range,
        old,
        change: Change::Put(item),
        condition,
    })
}

pub fn plan_delete(
    ctx: &Ctx,
    table: &str,
    key: &Item,
    condition: Option<Condition>,
) -> Result<Plan, Fault> {
    let schema = ctx.table(table)?;
    let (hash, range) = records::exact_key(&schema, key).map_err(fault)?;
    let old = existing(ctx, table, &hash, &range)?;
    Ok(Plan {
        table: table.to_owned(),
        schema,
        hash,
        range,
        old,
        change: Change::Delete,
        condition,
    })
}

pub fn plan_check(ctx: &Ctx, table: &str, key: &Item, condition: Condition) -> Result<Plan, Fault> {
    let schema = ctx.table(table)?;
    let (hash, range) = records::exact_key(&schema, key).map_err(fault)?;
    let old = existing(ctx, table, &hash, &range)?;
    Ok(Plan {
        table: table.to_owned(),
        schema,
        hash,
        range,
        old,
        change: Change::Nothing,
        condition: Some(condition),
    })
}

pub fn plan_update(
    ctx: &Ctx,
    table: &str,
    key: &Item,
    update: Option<&Update>,
    condition: Option<Condition>,
) -> Result<Plan, Fault> {
    let schema = ctx.table(table)?;
    let (hash, range) = records::exact_key(&schema, key).map_err(fault)?;
    let old = existing(ctx, table, &hash, &range)?;
    let mut new = old.clone().unwrap_or_else(|| key.clone());
    if let Some(update) = update {
        apply(update, &mut new, &schema.key_names()).map_err(super::invalid)?;
    }
    records::check(&schema, &new).map_err(fault)?;
    Ok(Plan {
        table: table.to_owned(),
        schema,
        hash,
        range,
        old,
        change: Change::Put(new),
        condition,
    })
}

fn reply(ctx: &Ctx, input: &Input, plan: &Plan, attributes: Option<Item>) -> Value {
    ctx.count(
        "ConsumedWriteCapacityUnits",
        &plan.table,
        None,
        plan.units(),
    );
    let mut out = json!({});
    if let Some(attributes) = attributes.filter(|a| !a.is_empty()) {
        out["Attributes"] = shown(&attributes);
    }
    if let Some(used) = capacity(input, &plan.table, plan.units()) {
        out["ConsumedCapacity"] = used;
    }
    out
}

fn run(ctx: &Ctx, input: &Input, plan: &Plan) -> Result<(), Fault> {
    if !plan.passes()? {
        ctx.count("ConditionalCheckFailedRequests", &plan.table, None, 1.0);
        return Err(failed(plan, input));
    }
    plan.commit(ctx)
}

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let table = table_name(input)?;
    let item = input::item(input, "Item")?;
    let places = input::places(input)?;
    let condition = input::condition(input, &places)?;
    input::all_used(&places)?;
    let returns = input::return_values(input, &["NONE", "ALL_OLD"])?;
    let plan = plan_put(ctx, table, item, condition)?;
    run(ctx, input, &plan)?;
    let old = if returns == "ALL_OLD" {
        plan.old.clone()
    } else {
        None
    };
    Ok(reply(ctx, input, &plan, old))
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let table = table_name(input)?;
    let key = input::item(input, "Key")?;
    let places = input::places(input)?;
    let condition = input::condition(input, &places)?;
    input::all_used(&places)?;
    let returns = input::return_values(input, &["NONE", "ALL_OLD"])?;
    let plan = plan_delete(ctx, table, &key, condition)?;
    run(ctx, input, &plan)?;
    let old = if returns == "ALL_OLD" {
        plan.old.clone()
    } else {
        None
    };
    Ok(reply(ctx, input, &plan, old))
}

pub fn update(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let table = table_name(input)?;
    let key = input::item(input, "Key")?;
    let places = input::places(input)?;
    let update = input::update(input, &places)?;
    let condition = input::condition(input, &places)?;
    input::all_used(&places)?;
    let returns = input::return_values(
        input,
        &["NONE", "ALL_OLD", "UPDATED_OLD", "ALL_NEW", "UPDATED_NEW"],
    )?;
    let plan = plan_update(ctx, table, &key, update.as_ref(), condition)?;
    run(ctx, input, &plan)?;
    let paths: Vec<_> = update
        .as_ref()
        .map(|u| u.paths().into_iter().cloned().collect())
        .unwrap_or_default();
    let attributes = match returns {
        "ALL_OLD" => plan.old.clone(),
        "ALL_NEW" => plan.new_item().cloned(),
        "UPDATED_OLD" => plan.old.as_ref().map(|old| project(old, &paths)),
        "UPDATED_NEW" => plan.new_item().map(|new| project(new, &paths)),
        _ => None,
    };
    Ok(reply(ctx, input, &plan, attributes))
}

/// Read units for an item: one per 4 KB, half that when not consistent.
pub fn read_units(size: usize, consistent: bool) -> f64 {
    let units = size.div_ceil(4096).max(1) as f64;
    if consistent { units } else { units / 2.0 }
}

pub fn get(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let table = table_name(input)?;
    let key = input::item(input, "Key")?;
    let places = input::places(input)?;
    let projection = input::projection(input, &places)?;
    input::all_used(&places)?;
    let schema = ctx.table(table)?;
    let (hash, range) = records::exact_key(&schema, &key).map_err(fault)?;
    let item = records::get(ctx.db, table, &hash, &range).map_err(fault)?;
    let mut out = json!({});
    let size = item.as_ref().map(item_size).unwrap_or(0);
    if let Some(item) = item {
        let item = match &projection {
            Some(paths) => project(&item, paths),
            None => item,
        };
        out["Item"] = shown(&item);
    }
    let consistent = input.flag("ConsistentRead").unwrap_or(false);
    ctx.count(
        "ConsumedReadCapacityUnits",
        table,
        None,
        read_units(size, consistent),
    );
    if let Some(used) = capacity(input, table, read_units(size, consistent)) {
        out["ConsumedCapacity"] = used;
    }
    Ok(out)
}
