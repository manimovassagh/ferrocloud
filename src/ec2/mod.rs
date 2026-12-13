//! EC2: instances, and the network around them (VPCs, subnets, security
//! groups, internet gateways, route tables, network ACLs), in EC2's own
//! kind of query protocol.
//!
//! What's real: the API as AWS's, with each region's default VPC and what
//! every VPC comes with (its main route table, default network ACL and
//! security group), the checks AWS makes (ranges inside their VPC and not
//! overlapping, what can't be deleted while something uses it), filters,
//! pages and tags. Each instance is a real Linux machine: a container on
//! its VPC's own network, at its private address, with its key pair's
//! user and its user data run once. Kept, not enforced: security group
//! rules (beyond the TCP ports they publish), routes and network ACLs.
//!
//! - `instances.rs`: instances: launching, describing, their states and
//!   attributes, and their root volumes.
//! - `runner.rs`: does what instances ask with their containers.
//! - `images.rs`: the AMIs there are, and their public SSM parameters.
//! - `types.rs`: instance types and where they're offered.
//! - `keys.rs`: key pairs.
//! - `vpcs.rs`: VPCs and their attributes, DHCP options and network ACLs.
//! - `subnets.rs`: subnets.
//! - `security_groups.rs`: security groups and their rules.
//! - `gateways.rs`: internet gateways.
//! - `route_tables.rs`: route tables, routes and associations.
//! - `tags.rs`: tags on any of them.
//! - `zones.rs`: regions, availability zones and account attributes.
//! - `defaults.rs`: a region's default VPC, and what a new VPC comes with.
//! - `input.rs`: the request's fields, lists, filters and tags.
//! - `filters.rs`: filters matched against what's kept.
//! - `cidr.rs`: IPv4 ranges.
//! - `xml.rs`: how replies are written.
//! - `records.rs`: the resources, in SQLite.
//! - `inventory.rs`: what it holds, for the web console.

mod cidr;
mod defaults;
mod filters;
mod gateways;
pub mod images;
mod input;
mod instances;
mod inventory;
mod keys;
mod records;
mod route_tables;
pub mod runner;
mod security_groups;
mod subnets;
mod tags;
mod types;
mod vpcs;
mod xml;
mod zones;

use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};

use crate::ACCOUNT;
use crate::engine::Engine;
use crate::metrics::Datum;
use crate::protocol::Fault;
use crate::service::{Call, Handled, Listing, Service, Worker};
use crate::store::Store;
use input::Fields;
use runner::Runner;

pub struct Ec2 {
    runner: Arc<Runner>,
}

impl Default for Ec2 {
    /// With the engine `DOCKER_HOST` names (or the usual one), and images
    /// from `FERROCLOUD_IMAGE_REGISTRY`.
    fn default() -> Self {
        let registry = std::env::var("FERROCLOUD_IMAGE_REGISTRY").unwrap_or_default();
        Self::new(Engine::from_env(), registry)
    }
}

impl Ec2 {
    /// With images from `registry` (Docker Hub when empty).
    pub fn new(engine: Engine, registry: String) -> Self {
        Self {
            runner: Arc::new(Runner::new(engine, registry)),
        }
    }
}

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// One change at a time: each operation (and each of the runner's steps)
/// reads what it changes and writes it back, so two at once would lose
/// one's change.
pub fn lock() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One kind of resource: how it's kept, named and not found.
pub struct Kind {
    /// As records and `DescribeTags` name it: `vpc`.
    pub name: &'static str,
    /// Its IDs' prefix: `vpc`.
    pub prefix: &'static str,
    /// The field holding its ID: `vpcId`.
    pub id_field: &'static str,
    /// The list a describe call answers with: `vpcSet`.
    pub set: &'static str,
    /// The error when it isn't there, and how its message names it.
    pub not_found: &'static str,
    pub label: &'static str,
}

pub const VPC: Kind = Kind {
    name: records::VPC,
    prefix: "vpc",
    id_field: "vpcId",
    set: "vpcSet",
    not_found: "InvalidVpcID.NotFound",
    label: "vpc ID",
};
pub const SUBNET: Kind = Kind {
    name: records::SUBNET,
    prefix: "subnet",
    id_field: "subnetId",
    set: "subnetSet",
    not_found: "InvalidSubnetID.NotFound",
    label: "subnet ID",
};
pub const SECURITY_GROUP: Kind = Kind {
    name: records::SECURITY_GROUP,
    prefix: "sg",
    id_field: "groupId",
    set: "securityGroupInfo",
    not_found: "InvalidGroup.NotFound",
    label: "security group",
};
pub const INTERNET_GATEWAY: Kind = Kind {
    name: records::INTERNET_GATEWAY,
    prefix: "igw",
    id_field: "internetGatewayId",
    set: "internetGatewaySet",
    not_found: "InvalidInternetGatewayID.NotFound",
    label: "internetGateway ID",
};
pub const ROUTE_TABLE: Kind = Kind {
    name: records::ROUTE_TABLE,
    prefix: "rtb",
    id_field: "routeTableId",
    set: "routeTableSet",
    not_found: "InvalidRouteTableID.NotFound",
    label: "routeTable ID",
};
pub const NETWORK_ACL: Kind = Kind {
    name: records::NETWORK_ACL,
    prefix: "acl",
    id_field: "networkAclId",
    set: "networkAclSet",
    not_found: "InvalidNetworkAclID.NotFound",
    label: "networkAcl ID",
};
pub const DHCP_OPTIONS: Kind = Kind {
    name: records::DHCP_OPTIONS,
    prefix: "dopt",
    id_field: "dhcpOptionsId",
    set: "dhcpOptionsSet",
    not_found: "InvalidDhcpOptionID.NotFound",
    label: "dhcpOption ID",
};

pub const NETWORK_INTERFACE: Kind = Kind {
    name: records::NETWORK_INTERFACE,
    prefix: "eni",
    id_field: "networkInterfaceId",
    set: "networkInterfaceSet",
    not_found: "InvalidNetworkInterfaceID.NotFound",
    label: "networkInterface ID",
};

pub const INSTANCE: Kind = Kind {
    name: records::INSTANCE,
    prefix: "i",
    id_field: "instanceId",
    set: "reservationSet",
    not_found: "InvalidInstanceID.NotFound",
    label: "instance ID",
};
pub const KEY_PAIR: Kind = Kind {
    name: records::KEY_PAIR,
    prefix: "key",
    id_field: "keyPairId",
    set: "keySet",
    not_found: "InvalidKeyPair.NotFound",
    label: "key pair",
};
pub const VOLUME: Kind = Kind {
    name: records::VOLUME,
    prefix: "vol",
    id_field: "volumeId",
    set: "volumeSet",
    not_found: "InvalidVolume.NotFound",
    label: "volume",
};

pub const KINDS: &[&Kind] = &[
    &VPC,
    &SUBNET,
    &SECURITY_GROUP,
    &INTERNET_GATEWAY,
    &ROUTE_TABLE,
    &NETWORK_ACL,
    &DHCP_OPTIONS,
    &NETWORK_INTERFACE,
    &INSTANCE,
    &KEY_PAIR,
    &VOLUME,
];

/// What every operation needs.
pub struct Ctx<'a> {
    store: &'a Store,
    region: String,
    fields: Fields,
}

impl Ctx<'_> {
    /// One resource, or the error EC2 gives when it isn't there.
    fn find(&self, kind: &Kind, id: &str) -> Result<Value, Fault> {
        records::get(self.store, kind.name, &self.region, id)
            .map_err(Fault::internal)?
            .ok_or_else(|| not_found(kind, id))
    }

    fn all(&self, kind: &Kind) -> Result<Vec<Value>, Fault> {
        records::all(self.store, kind.name, &self.region).map_err(Fault::internal)
    }

    fn add(&self, kind: &Kind, id: &str, body: &Value) -> Result<(), Fault> {
        records::add(self.store, kind.name, &self.region, id, body).map_err(Fault::internal)
    }

    fn put(&self, id: &str, body: &Value) -> Result<(), Fault> {
        records::put(self.store, id, body).map_err(Fault::internal)
    }

    fn remove(&self, id: &str) -> Result<(), Fault> {
        records::remove(self.store, id).map_err(Fault::internal)
    }

    /// The tags `TagSpecification` puts on a new resource of `kind`.
    fn new_tags(&self, kind: &Kind) -> Value {
        tag_set(&self.fields.tags_for(kind.name))
    }

    fn arn(&self, kind: &str, id: &str) -> String {
        format!("arn:aws:ec2:{}:{ACCOUNT}:{kind}/{id}", self.region)
    }
}

fn not_found(kind: &Kind, id: &str) -> Fault {
    Fault::bad_request(
        kind.not_found,
        format!("The {} '{id}' does not exist", kind.label),
    )
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::bad_request("InvalidParameterValue", message)
}

fn in_use(message: impl Into<String>) -> Fault {
    Fault::bad_request("DependencyViolation", message)
}

/// Tags as EC2 lists them.
pub fn tag_set(tags: &[(String, String)]) -> Value {
    Value::Array(
        tags.iter()
            .map(|(key, value)| json!({"key": key, "value": value}))
            .collect(),
    )
}

/// The answer of an operation that only says it worked.
fn done() -> Value {
    json!({"return": true})
}

/// A describe call: the resources of `kind` named in `ids` (all when
/// none), each made ready by `show`, through the filters, a page at a
/// time.
fn describe(
    ctx: &Ctx,
    kind: &Kind,
    ids: &str,
    aliases: &[(&str, &str)],
    show: impl Fn(Value) -> Value,
) -> Result<Value, Fault> {
    let ids = ctx.fields.values(ids);
    let all = ctx.all(kind)?;
    if let Some(missing) = ids
        .iter()
        .find(|id| !all.iter().any(|r| r[kind.id_field] == **id))
    {
        return Err(not_found(kind, missing));
    }
    let filters = ctx.fields.filters();
    let matching: Vec<Value> = all
        .into_iter()
        .filter(|r| ids.is_empty() || ids.iter().any(|id| r[kind.id_field] == *id))
        .map(show)
        .filter(|r| filters::matches(r, &filters, aliases))
        .collect();
    let (page, next) = page(ctx, matching)?;
    Ok(json!({ kind.set: page, "nextToken": next }))
}

/// One page of `items`, from `NextToken` for up to `MaxResults`, and the
/// token for the next.
fn page(ctx: &Ctx, items: Vec<Value>) -> Result<(Vec<Value>, Option<String>), Fault> {
    let start: usize = match ctx.fields.get("NextToken") {
        Some(token) => token
            .parse()
            .map_err(|_| invalid(format!("Invalid NextToken: {token}")))?,
        None => 0,
    };
    let size = ctx
        .fields
        .number("MaxResults")?
        .map(|n| n.max(1) as usize)
        .unwrap_or(usize::MAX);
    let end = start.saturating_add(size).min(items.len());
    let next = (end < items.len()).then(|| end.to_string());
    Ok((
        items.into_iter().skip(start).take(end - start).collect(),
        next,
    ))
}

impl Service for Ec2 {
    fn name(&self) -> &'static str {
        "ec2"
    }

    fn title(&self) -> &'static str {
        "EC2"
    }

    fn signing_names(&self) -> &'static [&'static str] {
        &["ec2"]
    }

    fn operations(&self) -> &'static [&'static str] {
        OPERATIONS
    }

    fn init(&self, store: &Store) -> Result<(), String> {
        records::init(store)?;
        // After a reset or a restart: clear away what's left.
        self.runner.check_soon();
        Ok(())
    }

    fn run(&self, store: Arc<Store>) -> Option<Worker> {
        Some(Box::pin(self.runner.clone().run(store)))
    }

    fn inventory(&self, store: &Store) -> Result<Vec<Listing>, String> {
        inventory::inventory(store)
    }

    fn gauges(&self, store: &Store, now: u64) -> Vec<Datum> {
        inventory::gauges(store, now)
    }

    fn handle<'a>(&'a self, call: Call, store: &'a Store) -> Handled<'a> {
        Box::pin(async move {
            let action = call.route.operation.clone().unwrap_or_default();
            let ctx = Ctx {
                store,
                region: call.route.region.clone(),
                fields: Fields::of(&call),
            };
            if ctx.fields.flag("DryRun") == Some(true) {
                return Err(Fault::bad_request(
                    "DryRunOperation",
                    "Request would have succeeded, but DryRun flag is set.",
                ));
            }
            if matches!(action.as_str(), "RunInstances" | "StartInstances") {
                self.engine_ready().await?;
            }
            let result = {
                let _one = lock();
                defaults::ensure(&ctx)?;
                run(&action, &ctx)?
            };
            let result = if action == "GetConsoleOutput" {
                self.console_output(result).await
            } else {
                result
            };
            self.runner.wake();
            Ok(xml::reply(&action, &result, &call.request_id))
        })
    }
}

impl Ec2 {
    /// Says why instances can't run when no container engine answers.
    async fn engine_ready(&self) -> Result<(), Fault> {
        let engine = &self.runner.engine;
        engine.ping().await.map_err(|e| {
            Fault::bad_request(
                "ContainerEngineUnavailable",
                format!(
                    "ferrocloud runs each instance in a container, and no container engine answers at {} ({e}). \
                     Run ferrocloud where Docker (or another engine with Docker's API) runs, or give its container \
                     the engine's socket: -v /var/run/docker.sock:/var/run/docker.sock",
                    engine.address()
                ),
            )
        })
    }

    /// `GetConsoleOutput`'s answer for an instance: what its container
    /// printed, in base64 as AWS gives it.
    async fn console_output(&self, instance: Value) -> Value {
        let id = instance["instanceId"].as_str().unwrap_or_default();
        let output = self
            .runner
            .engine
            .output(&runner::container(id), 2000)
            .await
            .unwrap_or_default();
        json!({
            "instanceId": id,
            "timestamp": crate::clock::iso8601(crate::clock::now()),
            "output": crate::base64::encode(output.as_bytes()),
        })
    }
}

const OPERATIONS: &[&str] = &[
    "AssociateRouteTable",
    "AttachInternetGateway",
    "AuthorizeSecurityGroupEgress",
    "AuthorizeSecurityGroupIngress",
    "CreateDefaultVpc",
    "CreateInternetGateway",
    "CreateKeyPair",
    "CreateRoute",
    "CreateRouteTable",
    "CreateSecurityGroup",
    "CreateSubnet",
    "CreateTags",
    "CreateVpc",
    "DeleteInternetGateway",
    "DeleteKeyPair",
    "DeleteRoute",
    "DeleteRouteTable",
    "DeleteSecurityGroup",
    "DeleteSubnet",
    "DeleteTags",
    "DeleteVpc",
    "DescribeAccountAttributes",
    "DescribeAvailabilityZones",
    "DescribeDhcpOptions",
    "DescribeImages",
    "DescribeInstanceAttribute",
    "DescribeInstanceCreditSpecifications",
    "DescribeInstanceStatus",
    "DescribeInstanceTypeOfferings",
    "DescribeInstanceTypes",
    "DescribeInstances",
    "DescribeInternetGateways",
    "DescribeKeyPairs",
    "DescribeNetworkAcls",
    "DescribeNetworkInterfaces",
    "DescribeRegions",
    "DescribeRouteTables",
    "DescribeSecurityGroupRules",
    "DescribeSecurityGroups",
    "DescribeSubnets",
    "DescribeTags",
    "DescribeVolumes",
    "DescribeVpcAttribute",
    "DescribeVpcs",
    "DetachInternetGateway",
    "DisassociateRouteTable",
    "GetConsoleOutput",
    "ImportKeyPair",
    "ModifyInstanceAttribute",
    "ModifyInstanceCreditSpecification",
    "ModifyInstanceMetadataOptions",
    "ModifySecurityGroupRules",
    "ModifySubnetAttribute",
    "ModifyVpcAttribute",
    "RebootInstances",
    "ReplaceRoute",
    "ReplaceRouteTableAssociation",
    "RevokeSecurityGroupEgress",
    "RevokeSecurityGroupIngress",
    "RunInstances",
    "StartInstances",
    "StopInstances",
    "TerminateInstances",
    "UpdateSecurityGroupRuleDescriptionsEgress",
    "UpdateSecurityGroupRuleDescriptionsIngress",
];

fn run(action: &str, ctx: &Ctx) -> Result<Value, Fault> {
    match action {
        "CreateVpc" => vpcs::create(ctx),
        "CreateDefaultVpc" => vpcs::create_default(ctx),
        "DescribeVpcs" => vpcs::describe(ctx),
        "DeleteVpc" => vpcs::delete(ctx),
        "DescribeVpcAttribute" => vpcs::describe_attribute(ctx),
        "ModifyVpcAttribute" => vpcs::modify_attribute(ctx),
        "DescribeDhcpOptions" => vpcs::describe_dhcp_options(ctx),
        "DescribeNetworkAcls" => vpcs::describe_network_acls(ctx),
        "DescribeNetworkInterfaces" => describe(
            ctx,
            &NETWORK_INTERFACE,
            "NetworkInterfaceId",
            &[
                ("group-id", "groupSet.groupId"),
                ("attachment.instance-id", "attachment.instanceId"),
            ],
            |eni| eni,
        ),
        "CreateSubnet" => subnets::create(ctx),
        "DescribeSubnets" => subnets::describe(ctx),
        "DeleteSubnet" => subnets::delete(ctx),
        "ModifySubnetAttribute" => subnets::modify_attribute(ctx),
        "CreateSecurityGroup" => security_groups::create(ctx),
        "DescribeSecurityGroups" => security_groups::describe(ctx),
        "DeleteSecurityGroup" => security_groups::delete(ctx),
        "AuthorizeSecurityGroupIngress" => security_groups::authorize(ctx, false),
        "AuthorizeSecurityGroupEgress" => security_groups::authorize(ctx, true),
        "RevokeSecurityGroupIngress" => security_groups::revoke(ctx, false),
        "RevokeSecurityGroupEgress" => security_groups::revoke(ctx, true),
        "DescribeSecurityGroupRules" => security_groups::describe_rules(ctx),
        "ModifySecurityGroupRules" => security_groups::modify_rules(ctx),
        "UpdateSecurityGroupRuleDescriptionsIngress" => security_groups::describe_again(ctx, false),
        "UpdateSecurityGroupRuleDescriptionsEgress" => security_groups::describe_again(ctx, true),
        "CreateInternetGateway" => gateways::create(ctx),
        "DescribeInternetGateways" => gateways::describe(ctx),
        "DeleteInternetGateway" => gateways::delete(ctx),
        "AttachInternetGateway" => gateways::attach(ctx),
        "DetachInternetGateway" => gateways::detach(ctx),
        "CreateRouteTable" => route_tables::create(ctx),
        "DescribeRouteTables" => route_tables::describe(ctx),
        "DeleteRouteTable" => route_tables::delete(ctx),
        "CreateRoute" => route_tables::create_route(ctx, false),
        "ReplaceRoute" => route_tables::create_route(ctx, true),
        "DeleteRoute" => route_tables::delete_route(ctx),
        "AssociateRouteTable" => route_tables::associate(ctx),
        "DisassociateRouteTable" => route_tables::disassociate(ctx),
        "ReplaceRouteTableAssociation" => route_tables::replace_association(ctx),
        "RunInstances" => instances::run_instances(ctx),
        "DescribeInstances" => instances::describe(ctx),
        "StartInstances" => instances::start(ctx),
        "StopInstances" => instances::stop(ctx),
        "RebootInstances" => instances::reboot(ctx),
        "TerminateInstances" => instances::terminate(ctx),
        "DescribeInstanceStatus" => instances::describe_status(ctx),
        "DescribeInstanceAttribute" => instances::describe_attribute(ctx),
        "ModifyInstanceAttribute" => instances::modify_attribute(ctx),
        "ModifyInstanceMetadataOptions" => instances::modify_metadata_options(ctx),
        "DescribeInstanceCreditSpecifications" => instances::describe_credits(ctx),
        "ModifyInstanceCreditSpecification" => instances::modify_credits(ctx),
        "GetConsoleOutput" => instances::for_console(ctx),
        "DescribeVolumes" => instances::describe_volumes(ctx),
        "DescribeImages" => images::describe(ctx),
        "DescribeInstanceTypes" => types::describe(ctx),
        "DescribeInstanceTypeOfferings" => types::describe_offerings(ctx),
        "ImportKeyPair" => keys::import(ctx),
        "CreateKeyPair" => keys::create(ctx),
        "DescribeKeyPairs" => keys::describe(ctx),
        "DeleteKeyPair" => keys::delete(ctx),
        "CreateTags" => tags::create(ctx),
        "DeleteTags" => tags::delete(ctx),
        "DescribeTags" => tags::describe(ctx),
        "DescribeAvailabilityZones" => zones::describe_availability_zones(ctx),
        "DescribeRegions" => zones::describe_regions(ctx),
        "DescribeAccountAttributes" => zones::describe_account_attributes(ctx),
        other => Err(Fault::bad_request(
            "InvalidAction",
            format!("ferrocloud doesn't support EC2's {other} yet"),
        )),
    }
}
