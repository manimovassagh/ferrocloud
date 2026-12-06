//! Dashboards: kept as the JSON body they're given, checked to be an
//! object with widgets.

use serde_json::{Value, json};

use super::records::{self, Dashboard};
use super::wire::texts;
use super::{Ctx, invalid, required};
use crate::ACCOUNT;
use crate::json_input::{Input, epoch};
use crate::protocol::Fault;

fn arn(name: &str) -> String {
    format!("arn:aws:cloudwatch::{ACCOUNT}:dashboard/{name}")
}

fn not_found(name: &str) -> Fault {
    Fault::new(
        404,
        "DashboardNotFoundError",
        format!("Dashboard {name} does not exist"),
    )
    .query_code("ResourceNotFound")
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = required(input, "DashboardName")?;
    if !name_ok(name) {
        return Err(invalid(
            "The value for field DashboardName contains invalid characters. It can only contain alphanumerics, dash (-) and underscore (_).",
        ));
    }
    let body = required(input, "DashboardBody")?;
    let invalid_body = |message: &str| {
        Fault::bad_request(
            "InvalidParameterInput",
            "The dashboard body is invalid, there are 1 validation errors",
        )
        .query_code("InvalidParameterInput")
        .with(
            "dashboardValidationMessages",
            json!([{ "DataPath": "/", "Message": message }]),
        )
    };
    let parsed: Value =
        serde_json::from_str(body).map_err(|_| invalid_body("Should be a JSON object"))?;
    let Some(object) = parsed.as_object() else {
        return Err(invalid_body("Should be an object"));
    };
    if object.get("widgets").is_some_and(|w| !w.is_array()) {
        return Err(invalid_body("Field widgets should be an array"));
    }
    records::save_dashboard(
        ctx.store,
        &Dashboard {
            name: name.to_owned(),
            body: body.to_owned(),
            modified: ctx.now,
        },
    )
    .map_err(Fault::internal)?;
    Ok(json!({ "DashboardValidationMessages": [] }))
}

pub fn get(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let name = required(input, "DashboardName")?;
    let found = records::dashboard(ctx.store, name)
        .map_err(Fault::internal)?
        .ok_or_else(|| not_found(name))?;
    Ok(json!({ "DashboardArn": arn(name), "DashboardBody": found.body, "DashboardName": name }))
}

pub fn list(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let prefix = input.text("DashboardNamePrefix").unwrap_or_default();
    let entries: Vec<Value> = records::dashboards(ctx.store)
        .map_err(Fault::internal)?
        .into_iter()
        .filter(|d| d.name.starts_with(prefix))
        .map(|d| {
            json!({
                "DashboardName": d.name,
                "DashboardArn": arn(&d.name),
                "LastModified": epoch(d.modified),
                "Size": d.body.len(),
            })
        })
        .collect();
    Ok(json!({ "DashboardEntries": entries }))
}

pub fn delete(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let names = texts(input.value("DashboardNames"));
    for name in &names {
        if records::dashboard(ctx.store, name)
            .map_err(Fault::internal)?
            .is_none()
        {
            return Err(not_found(name));
        }
    }
    for name in &names {
        records::delete_dashboard(ctx.store, name).map_err(Fault::internal)?;
    }
    Ok(json!({}))
}
