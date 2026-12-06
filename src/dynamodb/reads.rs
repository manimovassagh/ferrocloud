//! Queries (one partition, in sort key order) and scans (everything, in
//! a fixed order, optionally in parallel segments). Both page the way
//! DynamoDB does: `Limit` counts items read before the filter, a page
//! stops at 1 MB, and `LastEvaluatedKey` says where the next one starts.

use std::cmp::Ordering;

use serde_json::{Value as Json, json};

use super::input::{self, shown};
use super::items::read_units;
use super::{Ctx, capacity, fault, invalid, legacy, table_name};
use crate::json_input::Input;
use crate::protocol::Fault;
use crate::tables::evaluate::{holds, project};
use crate::tables::expression::{self, Comparison, Condition, Operand, Path, Step};
use crate::tables::records::{self, Index, Keep, KeyPart, Schema};
use crate::tables::value::{Item, Value, item_size};

/// The most a page holds, in bytes.
const PAGE: usize = 1024 * 1024;

/// What a read gives back of each item.
struct Shape<'a> {
    schema: &'a Schema,
    index: Option<&'a Index>,
    /// Whether to fetch the whole item from the table (a local index
    /// asked for all attributes).
    whole: bool,
    projection: Option<Vec<Path>>,
    count_only: bool,
}

impl Shape<'_> {
    fn new<'a>(
        schema: &'a Schema,
        index: Option<&'a Index>,
        input: &Input,
        projection: Option<Vec<Path>>,
    ) -> Result<Shape<'a>, Fault> {
        let select = input.text("Select");
        if projection.is_some()
            && input.text("ProjectionExpression").is_some()
            && select.is_some_and(|s| s != "SPECIFIC_ATTRIBUTES")
        {
            return Err(invalid(format!(
                "One or more parameter values were invalid: Cannot specify the ProjectionExpression when choosing to get {}",
                select.unwrap_or_default()
            )));
        }
        let mut whole = index.is_none();
        match (select, index) {
            (Some("ALL_ATTRIBUTES"), Some(index)) => {
                if index.global && index.keep != Keep::All {
                    return Err(invalid(format!(
                        "One or more parameter values were invalid: Select type ALL_ATTRIBUTES is not supported for global secondary index {} because its projection type is not ALL",
                        index.name
                    )));
                }
                whole = true;
            }
            (Some("ALL_PROJECTED_ATTRIBUTES"), None) => {
                return Err(invalid(
                    "One or more parameter values were invalid: Select type ALL_PROJECTED_ATTRIBUTES is not supported for a table",
                ));
            }
            (Some("SPECIFIC_ATTRIBUTES"), _) if projection.is_none() => {
                return Err(invalid(
                    "One or more parameter values were invalid: Select type SPECIFIC_ATTRIBUTES requires a ProjectionExpression or AttributesToGet",
                ));
            }
            (
                None
                | Some(
                    "ALL_ATTRIBUTES" | "ALL_PROJECTED_ATTRIBUTES" | "SPECIFIC_ATTRIBUTES" | "COUNT",
                ),
                _,
            ) => {}
            (Some(other), _) => return Err(invalid(format!("Unknown Select: {other}"))),
        }
        if let Some(index) = index
            && !index.global
            && projection.is_some()
        {
            // A local index fetches what it doesn't keep from the table.
            whole = true;
        }
        Ok(Shape {
            schema,
            index,
            whole,
            projection,
            count_only: select == Some("COUNT"),
        })
    }

    fn of(&self, item: &Item) -> Item {
        let base = match (self.index, self.whole) {
            (Some(index), false) => self.schema.kept(index, item),
            _ => item.clone(),
        };
        match &self.projection {
            Some(paths) => project(&base, paths),
            None => base,
        }
    }

    /// The attributes `LastEvaluatedKey` holds.
    fn key_of(&self, item: &Item) -> Item {
        let names = match self.index {
            Some(index) => self.schema.index_key_names(index),
            None => self.schema.key_names(),
        };
        names
            .into_iter()
            .filter_map(|n| item.get(n).map(|v| (n.to_owned(), v.clone())))
            .collect()
    }
}

fn index_named<'a>(schema: &'a Schema, input: &Input) -> Result<Option<&'a Index>, Fault> {
    let Some(name) = input.text("IndexName") else {
        return Ok(None);
    };
    let index = schema.index(name).ok_or_else(|| {
        invalid(format!(
            "The table does not have the specified index: {name}"
        ))
    })?;
    if index.global && input.flag("ConsistentRead") == Some(true) {
        return Err(invalid(
            "Consistent reads are not supported on global secondary indexes",
        ));
    }
    Ok(Some(index))
}

fn limit(input: &Input) -> Result<usize, Fault> {
    match input.number("Limit") {
        None => Ok(usize::MAX),
        Some(n) if n >= 1 => Ok(n as usize),
        Some(_) => Err(invalid(
            "1 validation error detected: Value at 'limit' failed to satisfy constraint: Member must have value greater than or equal to 1",
        )),
    }
}

/// The attribute a key condition's part is about.
fn about(part: &Condition) -> Option<&str> {
    fn name(o: &Operand) -> Option<&str> {
        match o {
            Operand::Path(path) if path.len() == 1 => match &path[0] {
                Step::Name(n) => Some(n.as_str()),
                Step::Index(_) => None,
            },
            _ => None,
        }
    }
    match part {
        Condition::Compare(a, _, b) => name(a).or_else(|| name(b)),
        Condition::Between(a, _, _) | Condition::BeginsWith(a, _) => name(a),
        _ => None,
    }
}

fn parts(condition: &Condition) -> Result<Vec<&Condition>, Fault> {
    match condition {
        Condition::And(a, b) => {
            let mut all = parts(a)?;
            all.extend(parts(b)?);
            Ok(all)
        }
        Condition::Or(_, _) => Err(invalid(
            "Invalid operator used in KeyConditionExpression: OR",
        )),
        Condition::Not(_) => Err(invalid(
            "Invalid operator used in KeyConditionExpression: NOT",
        )),
        other => Ok(vec![other]),
    }
}

/// The partition key's value, and the condition on the sort key if any.
fn key_condition(
    condition: &Condition,
    hash: &KeyPart,
    range: Option<&KeyPart>,
) -> Result<(Value, Option<Condition>), Fault> {
    let all = parts(condition)?;
    let mut hash_value = None;
    let mut range_condition = None;
    for part in all {
        match about(part) {
            Some(name) if name == hash.name => {
                let value = match part {
                    Condition::Compare(Operand::Path(_), Comparison::Equal, Operand::Value(v))
                    | Condition::Compare(Operand::Value(v), Comparison::Equal, Operand::Path(_)) => {
                        v.clone()
                    }
                    _ => return Err(invalid("Query key condition not supported")),
                };
                if hash_value.replace(value).is_some() {
                    return Err(invalid(
                        "KeyConditionExpressions must only contain one condition per key",
                    ));
                }
            }
            Some(name) if range.is_some_and(|r| r.name == name) => {
                let supported =
                    matches!(
                        part,
                        Condition::Compare(_, c, _) if *c != Comparison::NotEqual
                    ) || matches!(part, Condition::Between(..) | Condition::BeginsWith(..));
                if !supported {
                    return Err(invalid("Query key condition not supported"));
                }
                if range_condition.replace(part.clone()).is_some() {
                    return Err(invalid(
                        "KeyConditionExpressions must only contain one condition per key",
                    ));
                }
            }
            Some(other) => {
                return Err(invalid(format!(
                    "Query condition missed key schema element: {}; {other} is not a key attribute",
                    hash.name
                )));
            }
            None => return Err(invalid("Query key condition not supported")),
        }
    }
    let value = hash_value.ok_or_else(|| {
        invalid(format!(
            "Query condition missed key schema element: {}",
            hash.name
        ))
    })?;
    if value.kind() != hash.kind {
        return Err(invalid(
            "One or more parameter values were invalid: Condition parameter type does not match schema type",
        ));
    }
    Ok((value, range_condition))
}

/// Where an item stands in a query: its sort key, then its keys' texts.
type Standing = (Option<Value>, Vec<String>);

fn standing(
    schema: &Schema,
    index: Option<&Index>,
    range: Option<&KeyPart>,
    item: &Item,
) -> Result<Standing, Fault> {
    let sort = range.and_then(|r| item.get(&r.name).cloned());
    let position = records::position(schema, index, item)
        .map_err(|_| invalid("The provided starting key is invalid"))?;
    Ok((sort, position))
}

fn order(a: &Standing, b: &Standing) -> Ordering {
    let by_sort = match (&a.0, &b.0) {
        (Some(x), Some(y)) => x.order(y).unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    };
    by_sort.then_with(|| a.1.cmp(&b.1))
}

struct Page {
    items: Vec<Item>,
    scanned: usize,
    bytes: usize,
    last: Option<Item>,
}

fn reply(
    ctx: &Ctx,
    operation: &str,
    input: &Input,
    table: &str,
    shape: &Shape,
    page: Page,
) -> Json {
    let consistent = input.flag("ConsistentRead").unwrap_or(false);
    ctx.count(
        "ReturnedItemCount",
        table,
        Some(operation),
        page.items.len() as f64,
    );
    ctx.count(
        "ConsumedReadCapacityUnits",
        table,
        None,
        read_units(page.bytes, consistent),
    );
    let mut out = json!({ "Count": page.items.len(), "ScannedCount": page.scanned });
    if !shape.count_only {
        out["Items"] = Json::Array(page.items.iter().map(|i| shown(&shape.of(i))).collect());
    }
    if let Some(last) = &page.last {
        out["LastEvaluatedKey"] = shown(&shape.key_of(last));
    }
    if let Some(used) = capacity(input, table, read_units(page.bytes, consistent)) {
        out["ConsumedCapacity"] = used;
    }
    out
}

pub fn query(ctx: &Ctx, input: &Input) -> Result<Json, Fault> {
    let table = table_name(input)?;
    let places = input::places(input)?;
    if input.text("KeyConditionExpression").is_some() && input.value("KeyConditions").is_some() {
        return Err(invalid(
            "Can not use both expression and non-expression parameters in the same request: Non-expression parameters: {KeyConditions} Expression parameters: {KeyConditionExpression}",
        ));
    }
    let key = match (
        input.text("KeyConditionExpression"),
        input.object("KeyConditions"),
    ) {
        (Some(text), _) => expression::condition(text, &places)
            .map_err(|e| invalid(format!("Invalid KeyConditionExpression: {e}")))?,
        (None, Some(older)) => legacy::filter(older, None)?,
        (None, None) => {
            return Err(invalid(
                "Either the KeyConditions or KeyConditionExpression parameter must be specified in the request.",
            ));
        }
    };
    let filter = input::filter(input, &places, "QueryFilter")?;
    let projection = input::projection(input, &places)?;
    input::all_used(&places)?;
    let schema = ctx.table(table)?;
    let index = index_named(&schema, input)?;
    let (hash, range) = match index {
        Some(index) => (&index.hash, index.range.as_ref()),
        None => (&schema.hash, schema.range.as_ref()),
    };
    let (hash_value, range_condition) = key_condition(&key, hash, range)?;
    let shape = Shape::new(&schema, index, input, projection)?;
    let hash_text = hash_value.key_text().unwrap_or_default();
    let mut found: Vec<(Standing, Item)> = Vec::new();
    for item in records::partition(ctx.db, table, index.map(|i| i.name.as_str()), &hash_text)
        .map_err(fault)?
    {
        if let Some(condition) = &range_condition
            && !holds(condition, &item).map_err(invalid)?
        {
            continue;
        }
        found.push((standing(&schema, index, range, &item)?, item));
    }
    found.sort_by(|a, b| order(&a.0, &b.0));
    let forward = input.flag("ScanIndexForward").unwrap_or(true);
    if !forward {
        found.reverse();
    }
    let start = input::optional_item(input, "ExclusiveStartKey")?
        .map(|start| standing(&schema, index, range, &start))
        .transpose()?;
    let after = |s: &Standing| match &start {
        None => true,
        Some(start) => {
            order(s, start)
                == if forward {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
        }
    };
    let limit = limit(input)?;
    let mut page = Page {
        items: Vec::new(),
        scanned: 0,
        bytes: 0,
        last: None,
    };
    let mut rest = found.into_iter().filter(|(s, _)| after(s)).peekable();
    while let Some((_, item)) = rest.next() {
        page.scanned += 1;
        page.bytes += item_size(&item);
        let keep = match &filter {
            Some(condition) => holds(condition, &item).map_err(invalid)?,
            None => true,
        };
        let full = page.scanned >= limit || page.bytes >= PAGE;
        if full && rest.peek().is_some() {
            page.last = Some(item.clone());
        }
        if keep {
            page.items.push(item);
        }
        if full {
            break;
        }
    }
    Ok(reply(ctx, "Query", input, table, &shape, page))
}

/// Which of `total` segments an item's partition falls in.
fn segment_of(hash_text: &str, total: u64) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in hash_text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash % total
}

pub fn scan(ctx: &Ctx, input: &Input) -> Result<Json, Fault> {
    let table = table_name(input)?;
    let places = input::places(input)?;
    let filter = input::filter(input, &places, "ScanFilter")?;
    let projection = input::projection(input, &places)?;
    input::all_used(&places)?;
    let schema = ctx.table(table)?;
    let index = index_named(&schema, input)?;
    let shape = Shape::new(&schema, index, input, projection)?;
    let segment = match (input.number("Segment"), input.number("TotalSegments")) {
        (None, None) => None,
        (Some(segment), Some(total))
            if (1..=1_000_000).contains(&total) && (0..total).contains(&segment) =>
        {
            Some((segment as u64, total as u64))
        }
        (Some(_), Some(_)) => {
            return Err(invalid(
                "The Segment parameter is zero-based and must be less than parameter TotalSegments",
            ));
        }
        _ => {
            return Err(invalid(
                "The TotalSegments parameter is required but was not present in the request when Segment parameter is present",
            ));
        }
    };
    let mut after = match input::optional_item(input, "ExclusiveStartKey")? {
        Some(start) => Some(
            records::position(&schema, index, &start)
                .map_err(|_| invalid("The provided starting key is invalid"))?,
        ),
        None => None,
    };
    let index_name = index.map(|i| i.name.as_str());
    let limit = limit(input)?;
    let mut page = Page {
        items: Vec::new(),
        scanned: 0,
        bytes: 0,
        last: None,
    };
    const CHUNK: usize = 500;
    'pages: loop {
        let chunk =
            records::scan(ctx.db, table, index_name, after.as_deref(), CHUNK).map_err(fault)?;
        let exhausted = chunk.len() < CHUNK;
        for item in chunk {
            let position = records::position(&schema, index, &item).map_err(fault)?;
            after = Some(position.clone());
            if let Some((segment, total)) = segment
                && segment_of(&position[0], total) != segment
            {
                continue;
            }
            page.scanned += 1;
            page.bytes += item_size(&item);
            let keep = match &filter {
                Some(condition) => holds(condition, &item).map_err(invalid)?,
                None => true,
            };
            let full = page.scanned >= limit || page.bytes >= PAGE;
            if keep {
                page.items.push(item.clone());
            }
            if full {
                let more = !records::scan(ctx.db, table, index_name, after.as_deref(), 1)
                    .map_err(fault)?
                    .is_empty();
                if more {
                    page.last = Some(item);
                }
                break 'pages;
            }
        }
        if exhausted {
            break;
        }
    }
    Ok(reply(ctx, "Scan", input, table, &shape, page))
}
