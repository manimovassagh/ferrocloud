//! Tables: creating, describing, listing, updating and deleting them;
//! expiry (TTL), the backup settings Terraform reads, tags.
//!
//! A new table is ready at once, but its first description says
//! `CREATING`, as AWS's does, so waiters see the states in order.

use serde_json::{Map, Value, json};

use super::{Ctx, fault, invalid, table_name};
use crate::json_input::{Input, epoch, tags};
use crate::protocol::Fault;
use crate::tables::records::{self, Index, Keep, KeyPart, Schema};

/// The settings kept in a table's details, beside its keys.
fn details(schema: &Schema) -> &Value {
    &schema.details
}

fn check_name(name: &str) -> Result<(), Fault> {
    let good = (3..=255).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    if !good {
        return Err(invalid(format!(
            "1 validation error detected: Value '{name}' at 'tableName' failed to satisfy constraint: Member must satisfy regular expression pattern: [a-zA-Z0-9_.-]+"
        )));
    }
    Ok(())
}

/// The type an `AttributeDefinitions` entry gives an attribute.
fn defined(definitions: &[&Map<String, Value>], name: &str) -> Result<String, Fault> {
    definitions
        .iter()
        .find(|d| d.get("AttributeName").and_then(Value::as_str) == Some(name))
        .and_then(|d| d.get("AttributeType").and_then(Value::as_str))
        .map(str::to_owned)
        .ok_or_else(|| {
            invalid(format!(
                "One or more parameter values were invalid: Some index key attributes are not defined in AttributeDefinitions. Keys: [{name}], AttributeDefinitions: [{}]",
                definitions
                    .iter()
                    .filter_map(|d| d.get("AttributeName").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

/// A `KeySchema`: the partition key, then the sort key if there is one.
fn key_schema(
    list: Option<&Value>,
    definitions: &[&Map<String, Value>],
) -> Result<(KeyPart, Option<KeyPart>), Fault> {
    let list: Vec<&Map<String, Value>> = list
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    let part = |entry: &Map<String, Value>, kind: &str| -> Result<Option<KeyPart>, Fault> {
        if entry.get("KeyType").and_then(Value::as_str) != Some(kind) {
            return Ok(None);
        }
        let name = entry
            .get("AttributeName")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let attribute_kind = defined(definitions, name)?;
        if !["S", "N", "B"].contains(&attribute_kind.as_str()) {
            return Err(invalid(format!(
                "1 validation error detected: Value '{attribute_kind}' at 'attributeDefinitions.member.attributeType' failed to satisfy constraint: Member must satisfy enum value set: [B, N, S]"
            )));
        }
        Ok(Some(KeyPart {
            name: name.to_owned(),
            kind: attribute_kind,
        }))
    };
    let hash = match list.first() {
        Some(entry) => part(entry, "HASH")?,
        None => None,
    };
    let Some(hash) = hash else {
        return Err(invalid(
            "1 validation error detected: Value null at 'keySchema' failed to satisfy constraint: Member must not be null; the first key must be the HASH key",
        ));
    };
    let range = match list.get(1) {
        Some(entry) => Some(part(entry, "RANGE")?.ok_or_else(|| {
            invalid("Invalid KeySchema: The second KeySchemaElement must be a RANGE key")
        })?),
        None => None,
    };
    if list.len() > 2 {
        return Err(invalid(
            "Invalid KeySchema: at most two keys, HASH and RANGE",
        ));
    }
    Ok((hash, range))
}

fn keep(projection: Option<&Value>) -> Result<Keep, Fault> {
    let kind = projection
        .and_then(|p| p.get("ProjectionType"))
        .and_then(Value::as_str)
        .unwrap_or("ALL");
    Ok(match kind {
        "ALL" => Keep::All,
        "KEYS_ONLY" => Keep::KeysOnly,
        "INCLUDE" => Keep::Include(
            projection
                .and_then(|p| p.get("NonKeyAttributes"))
                .and_then(Value::as_array)
                .map(|l| {
                    l.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
        ),
        other => return Err(invalid(format!("Unknown ProjectionType: {other}"))),
    })
}

fn index_from(
    entry: &Map<String, Value>,
    definitions: &[&Map<String, Value>],
    global: bool,
) -> Result<Index, Fault> {
    let name = entry
        .get("IndexName")
        .and_then(Value::as_str)
        .filter(|n| n.len() >= 3)
        .ok_or_else(|| invalid("IndexName is required and must be at least 3 characters long"))?;
    let (hash, range) = key_schema(entry.get("KeySchema"), definitions)?;
    Ok(Index {
        name: name.to_owned(),
        hash,
        range,
        keep: keep(entry.get("Projection"))?,
        global,
    })
}

fn throughput(value: Option<&Value>) -> (i64, i64) {
    let get = |field: &str| {
        value
            .and_then(|v| v.get(field))
            .and_then(Value::as_i64)
            .unwrap_or(0)
    };
    (get("ReadCapacityUnits"), get("WriteCapacityUnits"))
}

/// Checks `BillingMode` against `ProvisionedThroughput`.
fn billing(mode: &str, given: Option<&Value>) -> Result<(), Fault> {
    match (mode, given.is_some()) {
        ("PROVISIONED", false) => Err(invalid(
            "One or more parameter values were invalid: ReadCapacityUnits and WriteCapacityUnits must both be specified when BillingMode is PROVISIONED",
        )),
        ("PAY_PER_REQUEST", true) => Err(invalid(
            "One or more parameter values were invalid: Neither ReadCapacityUnits nor WriteCapacityUnits can be specified when BillingMode is PAY_PER_REQUEST",
        )),
        ("PROVISIONED" | "PAY_PER_REQUEST", _) => Ok(()),
        (other, _) => Err(invalid(format!(
            "1 validation error detected: Value '{other}' at 'billingMode' failed to satisfy constraint: Member must satisfy enum value set: [PROVISIONED, PAY_PER_REQUEST]"
        ))),
    }
}

fn provisioned(read: i64, write: i64, billing_mode: &str) -> Value {
    let (read, write) = if billing_mode == "PAY_PER_REQUEST" {
        (0, 0)
    } else {
        (read, write)
    };
    json!({ "NumberOfDecreasesToday": 0, "ReadCapacityUnits": read, "WriteCapacityUnits": write })
}

fn key_schema_json(hash: &KeyPart, range: Option<&KeyPart>) -> Value {
    let mut list = vec![json!({ "AttributeName": hash.name, "KeyType": "HASH" })];
    if let Some(range) = range {
        list.push(json!({ "AttributeName": range.name, "KeyType": "RANGE" }));
    }
    Value::Array(list)
}

fn projection_json(keep: &Keep) -> Value {
    match keep {
        Keep::All => json!({ "ProjectionType": "ALL" }),
        Keep::KeysOnly => json!({ "ProjectionType": "KEYS_ONLY" }),
        Keep::Include(names) => json!({ "ProjectionType": "INCLUDE", "NonKeyAttributes": names }),
    }
}

/// A table as `DescribeTable` and the others give it.
pub fn description(
    ctx: &Ctx,
    name: &str,
    schema: &Schema,
    created: u64,
    status: &str,
) -> Result<Value, Fault> {
    let d = details(schema);
    let (count, size) = records::stats(ctx.db, name).map_err(fault)?;
    let mode = d["billing"].as_str().unwrap_or("PROVISIONED");
    let arn = ctx.table_arn(name);
    let mut out = json!({
        "TableName": name,
        "TableArn": arn,
        "TableId": d["id"],
        "TableStatus": status,
        "CreationDateTime": epoch(created),
        "AttributeDefinitions": d["attributes"],
        "KeySchema": key_schema_json(&schema.hash, schema.range.as_ref()),
        "ProvisionedThroughput": provisioned(d["read"].as_i64().unwrap_or(0), d["write"].as_i64().unwrap_or(0), mode),
        "TableSizeBytes": size,
        "ItemCount": count,
        "DeletionProtectionEnabled": d["deletion_protection"].as_bool().unwrap_or(false),
    });
    if mode == "PAY_PER_REQUEST" {
        out["BillingModeSummary"] = json!({
            "BillingMode": "PAY_PER_REQUEST",
            "LastUpdateToPayPerRequestDateTime": epoch(d["billing_changed"].as_u64().unwrap_or(created)),
        });
    }
    let (mut globals, mut locals) = (Vec::new(), Vec::new());
    for index in &schema.indexes {
        let (count, size) = records::index_stats(ctx.db, name, &index.name).map_err(fault)?;
        let mut entry = json!({
            "IndexName": index.name,
            "IndexArn": format!("{arn}/index/{}", index.name),
            "KeySchema": key_schema_json(&index.hash, index.range.as_ref()),
            "Projection": projection_json(&index.keep),
            "IndexSizeBytes": size,
            "ItemCount": count,
        });
        if index.global {
            let (read, write) = throughput(d["index_throughput"].get(&index.name));
            entry["IndexStatus"] =
                json!(d["index_status"][&index.name].as_str().unwrap_or("ACTIVE"));
            entry["ProvisionedThroughput"] = provisioned(read, write, mode);
            globals.push(entry);
        } else {
            locals.push(entry);
        }
    }
    if !globals.is_empty() {
        out["GlobalSecondaryIndexes"] = Value::Array(globals);
    }
    if !locals.is_empty() {
        out["LocalSecondaryIndexes"] = Value::Array(locals);
    }
    if let Some(stream) = d["stream"].as_object()
        && stream.get("StreamEnabled").and_then(Value::as_bool) == Some(true)
    {
        out["StreamSpecification"] = Value::Object(stream.clone());
        out["LatestStreamLabel"] = json!(crate::clock::iso8601_millis(created));
        out["LatestStreamArn"] = json!(format!(
            "{arn}/stream/{}",
            crate::clock::iso8601_millis(created)
        ));
    }
    if d["sse"]["Enabled"].as_bool() == Some(true) {
        let key = d["sse"]["KMSMasterKeyId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "arn:aws:kms:{}:{}:key/ferrocloud-dynamodb",
                    ctx.region,
                    crate::ACCOUNT
                )
            });
        out["SSEDescription"] =
            json!({ "Status": "ENABLED", "SSEType": "KMS", "KMSMasterKeyArn": key });
    }
    if let Some(class) = d["table_class"].as_str() {
        out["TableClassSummary"] = json!({ "TableClass": class });
    }
    Ok(out)
}

pub fn create(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = table_name(input)?;
    check_name(name)?;
    let definitions = input.objects("AttributeDefinitions");
    let (hash, range) = key_schema(input.value("KeySchema"), &definitions)?;
    let mut indexes = Vec::new();
    for entry in input.objects("LocalSecondaryIndexes") {
        let index = index_from(entry, &definitions, false)?;
        if index.hash != hash || index.range.is_none() || range.is_none() {
            return Err(invalid(
                "One or more parameter values were invalid: Table KeySchema does not have a range key, which is required when specifying a LocalSecondaryIndex",
            ));
        }
        indexes.push(index);
    }
    for entry in input.objects("GlobalSecondaryIndexes") {
        indexes.push(index_from(entry, &definitions, true)?);
    }
    let mut seen = std::collections::BTreeSet::new();
    for index in &indexes {
        if !seen.insert(index.name.clone()) {
            return Err(invalid(format!(
                "One or more parameter values were invalid: Duplicate index name: {}",
                index.name
            )));
        }
    }
    // Every defined attribute must be some key.
    let used: Vec<&str> = std::iter::once(&hash)
        .chain(range.as_ref())
        .chain(
            indexes
                .iter()
                .flat_map(|i| std::iter::once(&i.hash).chain(i.range.as_ref())),
        )
        .map(|p| p.name.as_str())
        .collect();
    if definitions.iter().any(|d| {
        !used.contains(
            &d.get("AttributeName")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
    }) {
        return Err(invalid(
            "One or more parameter values were invalid: Number of attributes in KeySchema does not exactly match number of attributes defined in AttributeDefinitions",
        ));
    }
    let mode = input.text("BillingMode").unwrap_or("PROVISIONED");
    billing(mode, input.value("ProvisionedThroughput"))?;
    let (read, write) = throughput(input.value("ProvisionedThroughput"));
    let mut index_throughput = Map::new();
    for entry in input.objects("GlobalSecondaryIndexes") {
        if let Some(name) = entry.get("IndexName").and_then(Value::as_str) {
            billing(mode, entry.get("ProvisionedThroughput"))?;
            index_throughput.insert(
                name.to_owned(),
                entry
                    .get("ProvisionedThroughput")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
    }
    let tag_map: Map<String, Value> = tags(&input.objects("Tags"))
        .into_iter()
        .map(|(k, v)| (k, json!(v)))
        .collect();
    let schema = Schema {
        hash,
        range,
        indexes,
        expiry: None,
        details: json!({
            "id": uuid(),
            "billing": mode,
            "billing_changed": ctx.now,
            "read": read,
            "write": write,
            "attributes": definitions,
            "index_throughput": index_throughput,
            "stream": input.value("StreamSpecification"),
            "sse": input.value("SSESpecification"),
            "deletion_protection": input.flag("DeletionProtectionEnabled").unwrap_or(false),
            "table_class": input.text("TableClass"),
            "tags": tag_map,
            "pitr": false,
        }),
    };
    records::create(ctx.db, name, &schema, ctx.now).map_err(fault)?;
    let mut description = description(ctx, name, &schema, ctx.now, "CREATING")?;
    if let Some(globals) = description["GlobalSecondaryIndexes"].as_array_mut() {
        for index in globals {
            index["IndexStatus"] = json!("CREATING");
        }
    }
    Ok(json!({ "TableDescription": description }))
}

/// A UUID-shaped table ID.
fn uuid() -> String {
    crate::protocol::request_id()
}

pub fn describe(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = table_name(input)?;
    ctx.table(name)?;
    let (schema, created) = records::load(ctx.db, name).map_err(fault)?;
    Ok(json!({ "Table": description(ctx, name, &schema, created, "ACTIVE")? }))
}

pub fn list(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let limit = input.number("Limit").unwrap_or(100);
    if !(1..=100).contains(&limit) {
        return Err(invalid(
            "1 validation error detected: Value at 'limit' failed to satisfy constraint: Member must have value less than or equal to 100",
        ));
    }
    let after = input.text("ExclusiveStartTableName").unwrap_or_default();
    let names: Vec<String> = records::names(ctx.db)
        .map_err(fault)?
        .into_iter()
        .filter(|n| n.as_str() > after)
        .collect();
    let page: Vec<&String> = names.iter().take(limit as usize).collect();
    let mut reply = json!({ "TableNames": page });
    if names.len() > page.len()
        && let Some(last) = page.last()
    {
        reply["LastEvaluatedTableName"] = json!(last);
    }
    Ok(reply)
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = table_name(input)?;
    ctx.table(name)?;
    let (schema, created) = records::load(ctx.db, name).map_err(fault)?;
    if schema.details["deletion_protection"].as_bool() == Some(true) {
        return Err(invalid(
            "Resource cannot be deleted as it is currently protected against deletion. Disable deletion protection first.",
        ));
    }
    let description = description(ctx, name, &schema, created, "DELETING")?;
    records::remove(ctx.db, name).map_err(fault)?;
    Ok(json!({ "TableDescription": description }))
}

pub fn update(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = table_name(input)?;
    ctx.table(name)?;
    let (mut schema, created) = records::load(ctx.db, name).map_err(fault)?;
    let d = &mut schema.details;
    let mode = input
        .text("BillingMode")
        .unwrap_or(d["billing"].as_str().unwrap_or("PROVISIONED"))
        .to_owned();
    if input
        .text("BillingMode")
        .is_some_and(|m| Some(m) != d["billing"].as_str())
    {
        billing(&mode, input.value("ProvisionedThroughput"))?;
        d["billing"] = json!(mode);
        d["billing_changed"] = json!(ctx.now);
    }
    if let Some(given) = input.value("ProvisionedThroughput") {
        if mode == "PAY_PER_REQUEST" {
            billing(&mode, Some(given))?;
        }
        let (read, write) = throughput(Some(given));
        d["read"] = json!(read);
        d["write"] = json!(write);
    }
    // New attribute definitions, for indexes created below.
    let mut definitions: Vec<Map<String, Value>> = d["attributes"]
        .as_array()
        .map(|l| l.iter().filter_map(|v| v.as_object().cloned()).collect())
        .unwrap_or_default();
    for given in input.objects("AttributeDefinitions") {
        let given_name = given.get("AttributeName");
        definitions.retain(|existing| existing.get("AttributeName") != given_name);
        definitions.push(given.clone());
    }
    d["attributes"] = json!(definitions);
    for field in ["StreamSpecification", "SSESpecification"] {
        if let Some(value) = input.value(field) {
            let key = if field == "StreamSpecification" {
                "stream"
            } else {
                "sse"
            };
            d[key] = value.clone();
        }
    }
    if let Some(on) = input.flag("DeletionProtectionEnabled") {
        d["deletion_protection"] = json!(on);
    }
    if let Some(class) = input.text("TableClass") {
        d["table_class"] = json!(class);
    }
    let mut creating = Vec::new();
    let definition_refs: Vec<&Map<String, Value>> = definitions.iter().collect();
    for change in input.objects("GlobalSecondaryIndexUpdates") {
        if let Some(create) = change.get("Create").and_then(Value::as_object) {
            let index = index_from(create, &definition_refs, true)?;
            if schema.index(&index.name).is_some() {
                return Err(invalid(format!(
                    "One or more parameter values were invalid: Attempting to create an index which already exists: {}",
                    index.name
                )));
            }
            schema.details["index_throughput"][&index.name] = create
                .get("ProvisionedThroughput")
                .cloned()
                .unwrap_or(Value::Null);
            records::build_index(ctx.db, name, &index).map_err(fault)?;
            creating.push(index.name.clone());
            schema.indexes.push(index);
        } else if let Some(update) = change.get("Update").and_then(Value::as_object) {
            let index_name = update
                .get("IndexName")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if schema.index(index_name).is_none() {
                return Err(Fault::bad_request(
                    "ResourceNotFoundException",
                    format!("Requested resource not found: Index: {index_name} not found"),
                ));
            }
            schema.details["index_throughput"][index_name] = update
                .get("ProvisionedThroughput")
                .cloned()
                .unwrap_or(Value::Null);
        } else if let Some(delete) = change.get("Delete").and_then(Value::as_object) {
            let index_name = delete
                .get("IndexName")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let before = schema.indexes.len();
            schema.indexes.retain(|i| i.name != index_name || !i.global);
            if schema.indexes.len() == before {
                return Err(Fault::bad_request(
                    "ResourceNotFoundException",
                    format!("Requested resource not found: Index: {index_name} not found"),
                ));
            }
            records::drop_index(ctx.db, name, index_name).map_err(fault)?;
        }
    }
    records::save(ctx.db, name, &schema).map_err(fault)?;
    let mut description = description(ctx, name, &schema, created, "UPDATING")?;
    if let Some(globals) = description["GlobalSecondaryIndexes"].as_array_mut() {
        for index in globals {
            if creating.iter().any(|c| index["IndexName"] == json!(c)) {
                index["IndexStatus"] = json!("CREATING");
            }
        }
    }
    Ok(json!({ "TableDescription": description }))
}

pub fn update_ttl(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = table_name(input)?;
    let mut schema = ctx.table(name)?;
    let spec = input
        .object("TimeToLiveSpecification")
        .ok_or_else(|| invalid("TimeToLiveSpecification is required"))?;
    let attribute = spec
        .get("AttributeName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let enabled = spec
        .get("Enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if attribute.is_empty() {
        return Err(invalid("TimeToLiveSpecification.AttributeName is required"));
    }
    match (enabled, &schema.expiry) {
        (true, Some(_)) => return Err(invalid("TimeToLive is already enabled")),
        (false, None) => return Err(invalid("TimeToLive is already disabled")),
        _ => {}
    }
    schema.expiry = enabled.then(|| attribute.to_owned());
    records::save(ctx.db, name, &schema).map_err(fault)?;
    records::set_expiry(ctx.db, name, schema.expiry.as_deref()).map_err(fault)?;
    Ok(json!({ "TimeToLiveSpecification": { "AttributeName": attribute, "Enabled": enabled } }))
}

pub fn describe_ttl(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let schema = ctx.table(table_name(input)?)?;
    Ok(json!({
        "TimeToLiveDescription": match &schema.expiry {
            Some(attribute) => json!({ "TimeToLiveStatus": "ENABLED", "AttributeName": attribute }),
            None => json!({ "TimeToLiveStatus": "DISABLED" }),
        }
    }))
}

fn backups(ctx: &Ctx, schema: &Schema) -> Value {
    let pitr = schema.details["pitr"].as_bool().unwrap_or(false);
    let mut recovery =
        json!({ "PointInTimeRecoveryStatus": if pitr { "ENABLED" } else { "DISABLED" } });
    if pitr {
        recovery["RecoveryPeriodInDays"] = json!(35);
        recovery["EarliestRestorableDateTime"] =
            epoch(schema.details["pitr_since"].as_u64().unwrap_or(ctx.now));
        recovery["LatestRestorableDateTime"] = epoch(ctx.now);
    }
    json!({
        "ContinuousBackupsDescription": {
            "ContinuousBackupsStatus": "ENABLED",
            "PointInTimeRecoveryDescription": recovery,
        }
    })
}

pub fn describe_backups(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let schema = ctx.table(table_name(input)?)?;
    Ok(backups(ctx, &schema))
}

pub fn update_backups(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = table_name(input)?;
    let mut schema = ctx.table(name)?;
    let on = input
        .object("PointInTimeRecoverySpecification")
        .and_then(|s| s.get("PointInTimeRecoveryEnabled"))
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            invalid("PointInTimeRecoverySpecification.PointInTimeRecoveryEnabled is required")
        })?;
    if on && schema.details["pitr"].as_bool() != Some(true) {
        schema.details["pitr_since"] = json!(ctx.now);
    }
    schema.details["pitr"] = json!(on);
    records::save(ctx.db, name, &schema).map_err(fault)?;
    Ok(backups(ctx, &schema))
}

/// The table a `ResourceArn` names.
fn by_arn(ctx: &Ctx, input: &Input) -> Result<(String, Schema), Fault> {
    let arn = input.required("ResourceArn", "ValidationException")?;
    let name = arn
        .split_once(":table/")
        .map(|(_, rest)| rest.split('/').next().unwrap_or(rest))
        .ok_or_else(|| {
            invalid(format!(
                "Invalid TableArn: Invalid ResourceArn provided as input {arn}"
            ))
        })?;
    let (schema, _) = records::load(ctx.db, name).map_err(|_| {
        Fault::bad_request(
            "ResourceNotFoundException",
            format!("Requested resource not found: ResourceArn: {arn} not found"),
        )
    })?;
    Ok((name.to_owned(), schema))
}

pub fn tag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let (name, mut schema) = by_arn(ctx, input)?;
    let new = tags(&input.objects("Tags"));
    if new.is_empty() {
        return Err(invalid(
            "1 validation error detected: Value null at 'tags' failed to satisfy constraint: Member must not be null",
        ));
    }
    if !schema.details["tags"].is_object() {
        schema.details["tags"] = json!({});
    }
    for (key, value) in new {
        schema.details["tags"][key] = json!(value);
    }
    records::save(ctx.db, &name, &schema).map_err(fault)?;
    Ok(json!({}))
}

pub fn untag(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let (name, mut schema) = by_arn(ctx, input)?;
    if let Some(tags) = schema.details["tags"].as_object_mut() {
        for key in input.texts("TagKeys") {
            tags.remove(&key);
        }
    }
    records::save(ctx.db, &name, &schema).map_err(fault)?;
    Ok(json!({}))
}

pub fn list_tags(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let (_, schema) = by_arn(ctx, input)?;
    let list: Vec<Value> = schema.details["tags"]
        .as_object()
        .map(|t| {
            t.iter()
                .map(|(k, v)| json!({ "Key": k, "Value": v }))
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({ "Tags": list }))
}
