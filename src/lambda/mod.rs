//! Lambda: functions that really run, over the functions core in
//! [`crate::functions`]. REST with JSON.
//!
//! What's real: functions from zip archives (in AWS's official runtime
//! images, which call ferrocloud's runtime API) and from container
//! images; invoking them (waiting for the answer, as events with retries
//! and destinations, or a dry run) with their output in CloudWatch Logs
//! and its tail in the answer; warm environments used again and cold
//! starts; timeouts and memory; versions, aliases with weights, layers in
//! `/opt`, environment variables, reserved concurrency, function URLs
//! served on ferrocloud's own port. Kept but not real: permissions
//! (resource policies), VPC settings, provisioned concurrency, code
//! signing, SnapStart, X-Ray.
//!
//! - `wire.rs`: which operation a request is, from its method and path.
//! - `records.rs`: functions, versions, aliases, URLs and layers in
//!   SQLite, as JSON.
//! - `code.rs`: code kept by its digest, from the request or S3; runtime
//!   images; the files an environment gets.
//! - `functions.rs`: creating, reading, listing, updating and deleting
//!   functions; versions.
//! - `settings.rs`: aliases, concurrency, permissions, tags, async
//!   settings and the account's.
//! - `invoke.rs`: running a function, its log lines, events with retries
//!   and destinations, its metrics.
//! - `layers.rs`: layers and their versions.
//! - `urls.rs`: function URLs: their settings, and serving them.
//! - `worker.rs`: getting functions ready (images pulled), async events,
//!   clearing idle environments.
//! - `inventory.rs`: functions and layers as the web console lists them.

mod code;
mod functions;
mod inventory;
mod invoke;
mod layers;
mod records;
mod settings;
mod urls;
mod wire;
mod worker;

use std::cell::RefCell;
use std::sync::Arc;

use rusqlite::Connection;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, mpsc};

use crate::engine::Engine;
use crate::functions::pool::Pool;
use crate::json_input::Input;
use crate::protocol::{Fault, Protocol, Reply};
use crate::service::{Call, Handled, Listing, Service, Worker};
use crate::store::Store;
use crate::{ACCOUNT, clock};

pub use code::path as code_path;

pub struct Lambda {
    pool: Arc<Pool>,
    wake: Arc<Notify>,
    /// Requests to run later: events.
    later: mpsc::UnboundedSender<invoke::Later>,
    inbox: std::sync::Mutex<Option<mpsc::UnboundedReceiver<invoke::Later>>>,
}

impl Default for Lambda {
    fn default() -> Self {
        Self::new(Engine::from_env())
    }
}

impl Lambda {
    pub fn new(engine: Engine) -> Self {
        let (later, inbox) = mpsc::unbounded_channel();
        Self {
            pool: Arc::new(Pool::new(engine)),
            wake: Arc::new(Notify::new()),
            later,
            inbox: std::sync::Mutex::new(Some(inbox)),
        }
    }
}

/// What every operation needs.
pub struct Ctx<'a> {
    db: &'a Connection,
    store: &'a Store,
    region: String,
    /// Milliseconds since 1970.
    now: u64,
    input: Input,
    query: &'a [(String, String)],
    /// The names in the path.
    names: Vec<String>,
    /// Where the request was sent, for URLs given back.
    host: String,
    /// Functions whose environments must go: they changed.
    changed: RefCell<Vec<String>>,
}

impl Ctx<'_> {
    fn arn(&self, name: &str) -> String {
        format!("arn:aws:lambda:{}:{ACCOUNT}:function:{name}", self.region)
    }

    fn name(&self, i: usize) -> &str {
        self.names.get(i).map_or("", String::as_str)
    }

    /// A query parameter.
    fn param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The function the path names, and the qualifier it or the query
    /// gives.
    fn function_and_qualifier(&self) -> (String, Option<String>) {
        let (name, qualifier) = wire::function_name(self.name(0));
        (
            name,
            qualifier.or_else(|| self.param("Qualifier").map(str::to_owned)),
        )
    }

    /// A function at `$LATEST`.
    fn function(&self, name: &str) -> Result<Value, Fault> {
        records::get(self.db, &self.region, records::FUNCTION, name)
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("Function not found: {}", self.arn(name))))
    }

    /// Keeps a function at `$LATEST`, and says its environments must go.
    fn save_function(&self, name: &str, config: &Value) -> Result<(), Fault> {
        records::put(self.db, &self.region, records::FUNCTION, name, config).map_err(internal)?;
        self.changed.borrow_mut().push(group(&self.region, name));
        Ok(())
    }

    /// A function's settings at a qualifier: `$LATEST`, a version, or an
    /// alias (its version, or one of its versions by their weights when
    /// `pick`). Gives back the settings and the version.
    fn resolve(
        &self,
        name: &str,
        qualifier: Option<&str>,
        pick: bool,
    ) -> Result<(Value, String), Fault> {
        let latest = self.function(name)?;
        let qualifier = match qualifier {
            None | Some("") | Some("$LATEST") => return Ok((latest, "$LATEST".into())),
            Some(q) => q,
        };
        let version = if qualifier.chars().all(|c| c.is_ascii_digit()) {
            qualifier.to_owned()
        } else {
            let alias = records::get(
                self.db,
                &self.region,
                records::ALIAS,
                &format!("{name}:{qualifier}"),
            )
            .map_err(internal)?
            .ok_or_else(|| {
                not_found(format!(
                    "Function not found: {}:{qualifier}",
                    self.arn(name)
                ))
            })?;
            if pick {
                settings::pick_version(&alias)
            } else {
                alias["FunctionVersion"]
                    .as_str()
                    .unwrap_or("$LATEST")
                    .to_owned()
            }
        };
        if version == "$LATEST" {
            return Ok((latest, version));
        }
        let config = records::get(
            self.db,
            &self.region,
            records::VERSION,
            &format!("{name}:{version}"),
        )
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("Function not found: {}:{version}", self.arn(name))))?;
        Ok((config, version))
    }
}

/// The ID environments of a function share.
fn group(region: &str, name: &str) -> String {
    format!("{region}:{name}")
}

fn internal(e: impl std::fmt::Display) -> Fault {
    Fault::new(500, "ServiceException", e.to_string())
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterValueException", message)
}

fn not_found(message: impl Into<String>) -> Fault {
    Fault::new(404, "ResourceNotFoundException", message)
}

fn conflict(message: impl Into<String>) -> Fault {
    Fault::new(409, "ResourceConflictException", message)
}

/// Lambda's time: `2026-12-13T18:33:37.123+0000`.
fn timestamp(ms: u64) -> String {
    clock::iso8601_millis(ms).replace('Z', "+0000")
}

/// A new revision ID, which changes with every change.
fn revision() -> String {
    crate::protocol::request_id()
}

/// That `RevisionId`, when given, is the one there.
fn check_revision(input: &Input, current: &Value) -> Result<(), Fault> {
    match input.text("RevisionId") {
        Some(given) if Some(given) != current["RevisionId"].as_str() => Err(Fault::new(
            412,
            "PreconditionFailedException",
            "The Revision Id provided does not match the latest Revision Id. Call the GetFunction/GetAlias API to retrieve the latest Revision Id",
        )),
        _ => Ok(()),
    }
}

/// A JSON object's fields, as given.
fn object(input: &Input, field: &str) -> Map<String, Value> {
    input.object(field).cloned().unwrap_or_default()
}

/// The status AWS answers each operation with, when it isn't 200.
fn status(operation: &str) -> u16 {
    match operation {
        "CreateFunction"
        | "PublishVersion"
        | "CreateAlias"
        | "AddPermission"
        | "PublishLayerVersion"
        | "CreateFunctionUrlConfig" => 201,
        "DeleteFunction"
        | "DeleteAlias"
        | "RemovePermission"
        | "DeleteFunctionConcurrency"
        | "DeleteLayerVersion"
        | "DeleteFunctionUrlConfig"
        | "DeleteFunctionEventInvokeConfig"
        | "TagResource"
        | "UntagResource" => 204,
        _ => 200,
    }
}

fn run(operation: &str, ctx: &Ctx) -> Result<Value, Fault> {
    match operation {
        "CreateFunction" => functions::create(ctx),
        "GetFunction" => functions::get(ctx),
        "GetFunctionConfiguration" => functions::get_configuration(ctx),
        "ListFunctions" => functions::list(ctx),
        "UpdateFunctionCode" => functions::update_code(ctx),
        "UpdateFunctionConfiguration" => functions::update_configuration(ctx),
        "DeleteFunction" => functions::delete(ctx),
        "PublishVersion" => functions::publish(ctx),
        "ListVersionsByFunction" => functions::versions(ctx),
        "CreateAlias" => settings::create_alias(ctx),
        "GetAlias" => settings::get_alias(ctx),
        "UpdateAlias" => settings::update_alias(ctx),
        "DeleteAlias" => settings::delete_alias(ctx),
        "ListAliases" => settings::list_aliases(ctx),
        "PutFunctionConcurrency" => settings::put_concurrency(ctx),
        "GetFunctionConcurrency" => settings::get_concurrency(ctx),
        "DeleteFunctionConcurrency" => settings::delete_concurrency(ctx),
        "AddPermission" => settings::add_permission(ctx),
        "GetPolicy" => settings::get_policy(ctx),
        "RemovePermission" => settings::remove_permission(ctx),
        "TagResource" => settings::tag(ctx),
        "UntagResource" => settings::untag(ctx),
        "ListTags" => settings::list_tags(ctx),
        "PutFunctionEventInvokeConfig" => settings::put_event_config(ctx, false),
        "UpdateFunctionEventInvokeConfig" => settings::put_event_config(ctx, true),
        "GetFunctionEventInvokeConfig" => settings::get_event_config(ctx),
        "DeleteFunctionEventInvokeConfig" => settings::delete_event_config(ctx),
        "ListFunctionEventInvokeConfigs" => settings::list_event_configs(ctx),
        "GetAccountSettings" => settings::account(ctx),
        "GetFunctionCodeSigningConfig" => {
            let (name, _) = ctx.function_and_qualifier();
            ctx.function(&name)?;
            Ok(json!({ "CodeSigningConfigArn": "", "FunctionName": name }))
        }
        "GetRuntimeManagementConfig" => {
            let (name, _) = ctx.function_and_qualifier();
            ctx.function(&name)?;
            Ok(json!({ "UpdateRuntimeOn": "Auto", "FunctionArn": ctx.arn(&name) }))
        }
        "ListProvisionedConcurrencyConfigs" => {
            let (name, _) = ctx.function_and_qualifier();
            ctx.function(&name)?;
            Ok(json!({ "ProvisionedConcurrencyConfigs": [] }))
        }
        "GetProvisionedConcurrencyConfig" => Err(Fault::new(
            404,
            "ProvisionedConcurrencyConfigNotFoundException",
            "No Provisioned Concurrency Config found for this function",
        )),
        "ListEventSourceMappings" => Ok(json!({ "EventSourceMappings": [] })),
        "PublishLayerVersion" => layers::publish(ctx),
        "GetLayerVersion" => layers::get(ctx),
        "GetLayerVersionByArn" => layers::get_by_arn(ctx),
        "ListLayerVersions" => layers::versions(ctx),
        "ListLayers" => layers::list(ctx),
        "DeleteLayerVersion" => layers::delete(ctx),
        "CreateFunctionUrlConfig" => urls::create(ctx),
        "GetFunctionUrlConfig" => urls::get(ctx),
        "UpdateFunctionUrlConfig" => urls::update(ctx),
        "DeleteFunctionUrlConfig" => urls::delete(ctx),
        "ListFunctionUrlConfigs" => urls::list(ctx),
        other => Err(Fault::new(
            501,
            "NotImplemented",
            format!(
                "ferrocloud's Lambda doesn't support {other} yet. What it does: /_ferrocloud/services"
            ),
        )),
    }
}

/// The operations that need a container engine before they keep anything.
const NEED_ENGINE: &[&str] = &[
    "CreateFunction",
    "UpdateFunctionCode",
    "Invoke",
    "InvokeAsync",
];

impl Lambda {
    /// Runs an operation that only changes records, in one transaction.
    fn respond(
        &self,
        call: &Call,
        store: &Store,
        operation: &str,
        names: Vec<String>,
    ) -> Result<Value, Fault> {
        let input = if call.body.iter().all(u8::is_ascii_whitespace) {
            Input::empty()
        } else {
            match serde_json::from_slice(&call.body) {
                Ok(Value::Object(map)) => Input::from_map(map),
                _ => {
                    return Err(Fault::bad_request(
                        "InvalidRequestContentException",
                        "Could not parse request body into json",
                    ));
                }
            }
        };
        let (result, changed) = {
            let db = store.db();
            let tx = db.unchecked_transaction().map_err(internal)?;
            let ctx = Ctx {
                db: &tx,
                store,
                region: call.route.region.clone(),
                now: clock::now_millis(),
                input,
                query: &call.query,
                names,
                host: call.route.host.clone(),
                changed: RefCell::default(),
            };
            let result = run(operation, &ctx);
            let changed = ctx.changed.take();
            drop(ctx);
            if result.is_ok() {
                tx.commit().map_err(internal)?;
            }
            (result, changed)
        };
        if result.is_ok() {
            for group in changed {
                let pool = self.pool.clone();
                tokio::spawn(async move { pool.forget(&group).await });
            }
            self.wake.notify_one();
        }
        result
    }
}

impl Service for Lambda {
    fn name(&self) -> &'static str {
        "lambda"
    }

    fn title(&self) -> &'static str {
        "Lambda"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["lambda"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        records::init(store)
    }

    fn serves_host(&self, host: &str) -> bool {
        urls::is_url_host(host)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            if urls::is_url_host(&call.route.host) {
                return urls::serve(self, call, store).await;
            }
            let Some((operation, names)) = wire::route(&call.method, &call.path, &call.query)
            else {
                return Err(Fault::new(
                    404,
                    "UnknownOperationException",
                    format!(
                        "ferrocloud's Lambda doesn't know {} {}. What it does: /_ferrocloud/services",
                        call.method, call.path
                    ),
                ));
            };
            if NEED_ENGINE.contains(&operation) {
                engine_ready(self.pool.engine()).await?;
            }
            let reply = match operation {
                "Invoke" | "InvokeAsync" => {
                    invoke::invoke(self, &call, store, operation, names).await?
                }
                _ => {
                    let result = self.respond(&call, store, operation, names)?;
                    match status(operation) {
                        204 => Reply::empty(204),
                        code => {
                            let mut reply = Reply::ok(Protocol::RestJson, result.to_string());
                            reply.status = code;
                            reply
                        }
                    }
                }
            };
            Ok(reply.operation(operation))
        })
    }

    fn run(&self, store: Arc<Store>) -> Option<Worker> {
        let inbox = self.inbox.lock().ok()?.take()?;
        Some(Box::pin(worker::run(
            self.pool.clone(),
            self.wake.clone(),
            self.later.clone(),
            inbox,
            store,
        )))
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store, &self.pool)
    }

    fn stop(&self) -> Option<Worker> {
        let pool = self.pool.clone();
        Some(Box::pin(async move { pool.clear().await }))
    }
}

/// That a container engine answers, else how to give ferrocloud one.
async fn engine_ready(engine: &Engine) -> Result<(), Fault> {
    engine.ping().await.map_err(|e| {
        Fault::new(
            503,
            "ContainerEngineUnavailable",
            format!(
                "Lambda runs functions in containers, and ferrocloud can't reach a container engine ({e}). \
                 Start Docker or another engine, or run ferrocloud with the engine's socket: \
                 -v /var/run/docker.sock:/var/run/docker.sock"
            ),
        )
    })
}

const OPERATIONS: &[&str] = &[
    "AddPermission",
    "CreateAlias",
    "CreateFunction",
    "CreateFunctionUrlConfig",
    "DeleteAlias",
    "DeleteFunction",
    "DeleteFunctionConcurrency",
    "DeleteFunctionEventInvokeConfig",
    "DeleteFunctionUrlConfig",
    "DeleteLayerVersion",
    "GetAccountSettings",
    "GetAlias",
    "GetFunction",
    "GetFunctionCodeSigningConfig",
    "GetFunctionConcurrency",
    "GetFunctionConfiguration",
    "GetFunctionEventInvokeConfig",
    "GetFunctionUrlConfig",
    "GetLayerVersion",
    "GetLayerVersionByArn",
    "GetPolicy",
    "GetProvisionedConcurrencyConfig",
    "GetRuntimeManagementConfig",
    "Invoke",
    "InvokeAsync",
    "ListAliases",
    "ListEventSourceMappings",
    "ListFunctionEventInvokeConfigs",
    "ListFunctionUrlConfigs",
    "ListFunctions",
    "ListLayerVersions",
    "ListLayers",
    "ListProvisionedConcurrencyConfigs",
    "ListTags",
    "ListVersionsByFunction",
    "PublishLayerVersion",
    "PublishVersion",
    "PutFunctionConcurrency",
    "PutFunctionEventInvokeConfig",
    "RemovePermission",
    "TagResource",
    "UntagResource",
    "UpdateAlias",
    "UpdateFunctionCode",
    "UpdateFunctionConfiguration",
    "UpdateFunctionEventInvokeConfig",
    "UpdateFunctionUrlConfig",
];

#[cfg(test)]
mod tests {
    #[test]
    fn operations_are_sorted() {
        let mut sorted = super::OPERATIONS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, super::OPERATIONS);
    }
}
