//! Secrets Manager: secrets with versions and staging labels, over the
//! secrets core in [`crate::secrets`]. JSON 1.1.
//!
//! What's real: values, versions, the `AWSCURRENT`/`AWSPREVIOUS` stages
//! and moving them, deleting with a recovery window and restoring, tags,
//! filters. Kept but not enforced: resource policies, the KMS key, and
//! rotation settings (rotating needs Lambda).
//!
//! - `secrets.rs`: creating, describing, listing, updating, deleting and
//!   restoring secrets; tags and resource policies.
//! - `values.rs`: getting and putting values, versions and their stages.
//! - `password.rs`: `GetRandomPassword`.
//! - `inventory.rs`: secrets as the web console lists them.

mod inventory;
mod password;
mod secrets;
mod values;

use serde_json::{Value, json};

use crate::json_input::{Input, epoch};
use crate::protocol::{Fault, Protocol, Reply};
use crate::secrets::records::{self, Entry, Problem};
use crate::service::{Call, Handled, Listing, Service};
use crate::store::Store;
use crate::{ACCOUNT, clock};

/// The secrets core's space for Secrets Manager's secrets.
const SPACE: &str = "secretsmanager";

/// The stage a new value goes to, and the one the one before moves to.
const CURRENT: &str = "AWSCURRENT";
const PREVIOUS: &str = "AWSPREVIOUS";

pub struct SecretsManager;

/// What every operation needs.
pub struct Ctx<'a> {
    store: &'a Store,
    now: u64,
    region: String,
}

impl Ctx<'_> {
    /// A new secret's ARN: its name and six random characters, as AWS
    /// makes them.
    fn new_arn(&self, name: &str) -> String {
        let suffix: String = crate::sts::random("", 6)
            .chars()
            .map(|c| c.to_ascii_lowercase())
            .collect();
        format!(
            "arn:aws:secretsmanager:{}:{ACCOUNT}:secret:{name}-{suffix}",
            self.region
        )
    }
}

/// The core's problems, worded as Secrets Manager does.
fn fault(problem: Problem) -> Fault {
    match problem {
        Problem::NoEntry(_) => not_found(),
        Problem::Exists(name) => Fault::bad_request(
            "ResourceExistsException",
            format!("The operation failed because the secret {name} already exists."),
        ),
        Problem::NoVersion(id) => Fault::bad_request(
            "ResourceNotFoundException",
            format!("Secrets Manager can't find the specified secret version: {id}"),
        ),
        Problem::Internal(e) => Fault::internal(e),
    }
}

fn not_found() -> Fault {
    Fault::bad_request(
        "ResourceNotFoundException",
        "Secrets Manager can't find the specified secret.",
    )
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterException", message)
}

fn marked_for_deletion() -> Fault {
    Fault::bad_request(
        "InvalidRequestException",
        "You can't perform this operation on the secret because it was marked for deletion.",
    )
}

fn arn(entry: &Entry) -> String {
    entry.details["arn"].as_str().unwrap_or_default().to_owned()
}

/// The secret `SecretId` names: its name, its ARN, or its ARN without
/// the random suffix. Found even when marked for deletion.
fn find(ctx: &Ctx, id: &str) -> Result<Entry, Fault> {
    if !id.starts_with("arn:") {
        return records::get(ctx.store, SPACE, id, ctx.now).map_err(fault);
    }
    records::list(ctx.store, SPACE, ctx.now)
        .map_err(fault)?
        .into_iter()
        .find(|e| {
            let full = arn(e);
            full == id
                || full
                    .rsplit_once('-')
                    .is_some_and(|(partial, _)| partial == id)
        })
        .ok_or_else(not_found)
}

/// As [`find`], but a secret marked for deletion is an error.
fn live(ctx: &Ctx, id: &str) -> Result<Entry, Fault> {
    let entry = find(ctx, id)?;
    if entry.goes_at.is_some() {
        return Err(marked_for_deletion());
    }
    Ok(entry)
}

/// `SecretId`, which most operations need.
fn secret_id(input: &Input) -> Result<&str, Fault> {
    input.required("SecretId", "InvalidParameterException")
}

/// The ARN and name every reply starts with.
fn named(entry: &Entry) -> Value {
    json!({ "ARN": arn(entry), "Name": entry.name })
}

/// Seconds since 1970 of a day's start, as `LastAccessedDate` is given.
fn day(ms: u64) -> Value {
    epoch(ms - ms % 86_400_000)
}

fn run(operation: &str, ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    match operation {
        "CreateSecret" => secrets::create(ctx, input),
        "DescribeSecret" => secrets::describe(ctx, input),
        "ListSecrets" => secrets::list(ctx, input),
        "UpdateSecret" => secrets::update(ctx, input),
        "DeleteSecret" => secrets::delete(ctx, input),
        "RestoreSecret" => secrets::restore(ctx, input),
        "TagResource" => secrets::tag(ctx, input),
        "UntagResource" => secrets::untag(ctx, input),
        "GetResourcePolicy" => secrets::get_policy(ctx, input),
        "PutResourcePolicy" => secrets::put_policy(ctx, input),
        "DeleteResourcePolicy" => secrets::delete_policy(ctx, input),
        "ValidateResourcePolicy" => Ok(json!({
            "PolicyValidationPassed": true,
            "ValidationErrors": [],
        })),
        "GetSecretValue" => values::get(ctx, input),
        "BatchGetSecretValue" => values::batch_get(ctx, input),
        "PutSecretValue" => values::put(ctx, input),
        "ListSecretVersionIds" => values::list_versions(ctx, input),
        "UpdateSecretVersionStage" => values::move_stage(ctx, input),
        "GetRandomPassword" => password::random(input),
        other => Err(Fault::bad_request(
            "InvalidRequestException",
            format!(
                "ferrocloud's Secrets Manager doesn't support {other} yet. What it does: /_ferrocloud/services"
            ),
        )),
    }
}

impl Service for SecretsManager {
    fn name(&self) -> &'static str {
        "secretsmanager"
    }

    fn title(&self) -> &'static str {
        "Secrets Manager"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["secretsmanager"]
    }

    fn target_prefixes(&self) -> &'static [&'static str] {
        &["secretsmanager"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        records::init(store)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            let input = Input::of(&call)?;
            let ctx = Ctx {
                store,
                now: clock::now_millis(),
                region: call.route.region.clone(),
            };
            let operation = call.route.operation.as_deref().unwrap_or_default();
            let result = run(operation, &ctx, &input)?;
            Ok(Reply::ok(Protocol::Json11, result.to_string()))
        })
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store)
    }
}

const OPERATIONS: &[&str] = &[
    "BatchGetSecretValue",
    "CreateSecret",
    "DeleteResourcePolicy",
    "DeleteSecret",
    "DescribeSecret",
    "GetRandomPassword",
    "GetResourcePolicy",
    "GetSecretValue",
    "ListSecretVersionIds",
    "ListSecrets",
    "PutResourcePolicy",
    "PutSecretValue",
    "RestoreSecret",
    "TagResource",
    "UntagResource",
    "UpdateSecret",
    "UpdateSecretVersionStage",
    "ValidateResourcePolicy",
];

/// A secret another service keeps its own value in (RDS a database's
/// password, when asked to manage it): made, or given a new current value
/// when it's there. Gives back its ARN.
pub fn keep_for_service(
    store: &Store,
    region: &str,
    name: &str,
    description: &str,
    value: &str,
) -> Result<String, String> {
    let ctx = Ctx {
        store,
        now: clock::now_millis(),
        region: region.to_owned(),
    };
    let entry = match records::find(store, SPACE, name, ctx.now).map_err(|e| format!("{e:?}"))? {
        Some(entry) => entry,
        None => {
            let details =
                json!({ "arn": ctx.new_arn(name), "description": description, "tags": {} });
            records::create(store, SPACE, name, &details, ctx.now).map_err(|e| format!("{e:?}"))?
        }
    };
    values::add(
        &ctx,
        &entry,
        crate::secrets::records::Secret::Text(value.to_owned()),
        None,
        vec![CURRENT.to_owned()],
    )
    .map_err(|e| e.message)?;
    Ok(entry.details["arn"].as_str().unwrap_or_default().to_owned())
}
