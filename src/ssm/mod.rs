//! Systems Manager Parameter Store: parameters with versions, labels and
//! paths, over the secrets core in [`crate::secrets`]. JSON 1.1.
//!
//! What's real: values, versions and history, labels, selectors
//! (`name:3`, `name:label`), paths with recursion and paging, filters,
//! tags. A `SecureString` is given back as it was put with
//! `WithDecryption`, and as an opaque base64 text without it, the way an
//! app that forgets to decrypt would see on AWS. Kept but not enforced:
//! KMS keys, tiers, policies and allowed patterns.
//!
//! - `parameters.rs`: putting, getting (one, many, by path), deleting and
//!   describing parameters.
//! - `history.rs`: a parameter's versions, and labels on them.
//! - `tags.rs`: tags on parameters.
//! - `inventory.rs`: parameters as the web console lists them.

mod history;
mod inventory;
mod parameters;
mod tags;

use serde_json::{Value, json};

use crate::json_input::{Input, epoch};
use crate::protocol::{Fault, Protocol, Reply};
use crate::secrets::records::{self, Entry, Problem, Secret, Version};
use crate::service::{Call, Handled, Listing, Service};
use crate::store::Store;
use crate::{ACCOUNT, base64, clock};

/// The secrets core's space for parameters.
const SPACE: &str = "ssm";

/// Who changed a parameter, as AWS names the caller.
const USER: &str = "arn:aws:iam::000000000000:root";

pub struct Ssm;

/// What every operation needs.
pub struct Ctx<'a> {
    store: &'a Store,
    now: u64,
    region: String,
}

impl Ctx<'_> {
    fn arn(&self, name: &str) -> String {
        let name = name.strip_prefix('/').unwrap_or(name);
        format!("arn:aws:ssm:{}:{ACCOUNT}:parameter/{name}", self.region)
    }
}

/// The core's problems, worded as SSM does.
fn fault(problem: Problem) -> Fault {
    match problem {
        Problem::NoEntry(name) => not_found(&name),
        Problem::Exists(_) => Fault::bad_request(
            "ParameterAlreadyExists",
            "The parameter already exists. To overwrite this value, set the overwrite option in the request to true.",
        ),
        Problem::NoVersion(v) => Fault::bad_request(
            "ParameterVersionNotFound",
            format!(
                "Systems Manager could not find version {v}. Verify the version and try again."
            ),
        ),
        Problem::Internal(e) => Fault::internal(e),
    }
}

fn not_found(name: &str) -> Fault {
    Fault::bad_request("ParameterNotFound", format!("Parameter {name} not found."))
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("ValidationException", message)
}

/// The parameter `Name` asks for.
fn name_in(input: &Input) -> Result<&str, Fault> {
    input.required("Name", "ValidationException")
}

/// A name with its selector split off: `/db/url:3` or `/db/url:prod`.
fn selected(name: &str) -> (&str, Option<&str>) {
    match name.split_once(':') {
        Some((name, selector)) => (name, Some(selector)),
        None => (name, None),
    }
}

/// The version a name's selector picks, or the newest.
fn version_of(ctx: &Ctx, name: &str, selector: Option<&str>) -> Result<Version, Fault> {
    let versions = records::versions(ctx.store, SPACE, name).map_err(fault)?;
    let Some(selector) = selector else {
        return versions.into_iter().next().ok_or_else(|| not_found(name));
    };
    let found = match selector.parse::<i64>() {
        Ok(number) => versions.into_iter().find(|v| v.number == number),
        Err(_) => versions
            .into_iter()
            .find(|v| v.labels.iter().any(|l| l == selector)),
    };
    found.ok_or_else(|| {
        Fault::bad_request(
            "ParameterVersionNotFound",
            format!(
                "Systems Manager could not find version {selector} of {name}. Verify the version and try again."
            ),
        )
    })
}

/// A value as the caller sees it: a `SecureString` read without
/// decrypting is opaque.
fn shown(version: &Version, decrypt: bool) -> String {
    let text = match &version.value {
        Secret::Text(text) => text.clone(),
        Secret::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    };
    if version.details["type"] == "SecureString" && !decrypt {
        return base64::encode(format!("ferrocloud-kms:{text}").as_bytes());
    }
    text
}

/// A parameter's version as `GetParameter` gives it.
fn parameter(
    ctx: &Ctx,
    entry: &Entry,
    version: &Version,
    selector: Option<&str>,
    decrypt: bool,
) -> Value {
    let mut reply = json!({
        "Name": entry.name,
        "Type": version.details["type"],
        "Value": shown(version, decrypt),
        "Version": version.number,
        "LastModifiedDate": epoch(version.created),
        "ARN": ctx.arn(&entry.name),
        "DataType": version.details["data_type"],
    });
    if let Some(selector) = selector {
        reply["Selector"] = json!(format!(":{selector}"));
    }
    reply
}

fn run(operation: &str, ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    match operation {
        "PutParameter" => parameters::put(ctx, input),
        "GetParameter" => parameters::get(ctx, input),
        "GetParameters" => parameters::get_many(ctx, input),
        "GetParametersByPath" => parameters::by_path(ctx, input),
        "DeleteParameter" => parameters::delete(ctx, input),
        "DeleteParameters" => parameters::delete_many(ctx, input),
        "DescribeParameters" => parameters::describe(ctx, input),
        "GetParameterHistory" => history::history(ctx, input),
        "LabelParameterVersion" => history::label(ctx, input),
        "UnlabelParameterVersion" => history::unlabel(ctx, input),
        "AddTagsToResource" => tags::add(ctx, input),
        "RemoveTagsFromResource" => tags::remove(ctx, input),
        "ListTagsForResource" => tags::list(ctx, input),
        other => Err(Fault::bad_request(
            "InvalidAction",
            format!(
                "ferrocloud's Systems Manager doesn't support {other} yet. What it does: /_ferrocloud/services"
            ),
        )),
    }
}

impl Service for Ssm {
    fn name(&self) -> &'static str {
        "ssm"
    }

    fn title(&self) -> &'static str {
        "Systems Manager"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["ssm"]
    }

    fn target_prefixes(&self) -> &'static [&'static str] {
        &["AmazonSSM"]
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
    "AddTagsToResource",
    "DeleteParameter",
    "DeleteParameters",
    "DescribeParameters",
    "GetParameter",
    "GetParameterHistory",
    "GetParameters",
    "GetParametersByPath",
    "LabelParameterVersion",
    "ListTagsForResource",
    "PutParameter",
    "RemoveTagsFromResource",
    "UnlabelParameterVersion",
];
