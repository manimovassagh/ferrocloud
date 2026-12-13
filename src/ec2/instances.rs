//! Instances: launching them, describing them, and asking them to stop,
//! start, reboot and terminate. Asking only changes the record; the
//! runner (`runner.rs`) does it with the container and moves the record
//! on, through the states in AWS's order.
//!
//! Each instance comes with its primary network interface and its root
//! volume, kept as their own records as AWS keeps them.

use serde_json::{Value, json};

use super::cidr::{self, Cidr};
use super::{
    Ctx, INSTANCE, NETWORK_INTERFACE, SECURITY_GROUP, SUBNET, VOLUME, defaults,
    describe as describe_kind, done, filters, images, invalid, keys, page, records, types,
};
use crate::ACCOUNT;
use crate::protocol::Fault;

pub const PENDING: &str = "pending";
pub const RUNNING: &str = "running";
pub const SHUTTING_DOWN: &str = "shutting-down";
pub const TERMINATED: &str = "terminated";
pub const STOPPING: &str = "stopping";
pub const STOPPED: &str = "stopped";

/// An instance's state as EC2 writes it: its code and name.
pub fn state(name: &str) -> Value {
    let code = match name {
        PENDING => 0,
        RUNNING => 16,
        SHUTTING_DOWN => 32,
        TERMINATED => 48,
        STOPPING => 64,
        _ => 80,
    };
    json!({"code": code, "name": name})
}

pub fn state_of(instance: &Value) -> &str {
    instance["instanceState"]["name"]
        .as_str()
        .unwrap_or_default()
}

/// `ip-10-0-1-4.ec2.internal`: the private DNS name AWS gives an address.
pub fn dns_name(region: &str, ip: &str) -> String {
    let host = format!("ip-{}", ip.replace('.', "-"));
    if region == "us-east-1" {
        format!("{host}.ec2.internal")
    } else {
        format!("{host}.{region}.compute.internal")
    }
}

/// The host name an instance calls itself: `ip-10-0-1-4`.
pub fn host_name(ip: &str) -> String {
    format!("ip-{}", ip.replace('.', "-"))
}

fn now() -> String {
    crate::clock::iso8601_millis(crate::clock::now_millis())
}

/// The first address of `subnet` no interface has, past the four AWS
/// keeps for itself.
fn free_address(ctx: &Ctx, subnet: &Value, taken_now: &[String]) -> Result<String, Fault> {
    let range = subnet["cidrBlock"]
        .as_str()
        .and_then(Cidr::parse)
        .ok_or_else(|| Fault::internal("a subnet without a range"))?;
    let used: Vec<String> = ctx
        .all(&NETWORK_INTERFACE)?
        .into_iter()
        .filter_map(|eni| eni["privateIpAddress"].as_str().map(str::to_owned))
        .chain(taken_now.iter().cloned())
        .collect();
    (4..range.size().saturating_sub(1) as u32)
        .map(|n| range.address(n))
        .find(|ip| !used.contains(ip))
        .ok_or_else(|| {
            Fault::bad_request(
                "InsufficientFreeAddressesInSubnet",
                format!(
                    "There are not enough free addresses in subnet '{}' to satisfy the requested number of instances.",
                    subnet["subnetId"].as_str().unwrap_or_default()
                ),
            )
        })
}

/// The subnet an instance goes in: the one asked for, else the default
/// VPC's in the zone asked for (or its first).
fn subnet_for(ctx: &Ctx) -> Result<Value, Fault> {
    let asked = ctx
        .fields
        .get("NetworkInterface.1.SubnetId")
        .or(ctx.fields.get("SubnetId"));
    if let Some(id) = asked {
        return ctx.find(&SUBNET, id);
    }
    let vpc = defaults::default_vpc_id(ctx)?.ok_or_else(|| {
        Fault::bad_request(
            "VPCIdNotSpecified",
            "No default VPC for this user. Give a subnet (SubnetId) to launch in.",
        )
    })?;
    let zone = ctx.fields.get("Placement.AvailabilityZone");
    ctx.all(&SUBNET)?
        .into_iter()
        .filter(|s| s["vpcId"] == vpc.as_str() && s["defaultForAz"] == true)
        .find(|s| zone.is_none_or(|z| s["availabilityZone"] == z))
        .ok_or_else(|| {
            invalid(format!(
                "Value ({}) for parameter availabilityZone is invalid.",
                zone.unwrap_or_default()
            ))
        })
}

/// The security groups an instance gets, by ID or by name, in the
/// subnet's VPC; the VPC's default group when none are asked for.
fn groups_for(ctx: &Ctx, vpc_id: &str, subnet_id: &str) -> Result<Vec<Value>, Fault> {
    let all = ctx.all(&SECURITY_GROUP)?;
    let mut ids = ctx.fields.values("SecurityGroupId");
    ids.extend(ctx.fields.values("NetworkInterface.1.SecurityGroupId"));
    let mut found = Vec::new();
    for id in &ids {
        let group = ctx.find(&SECURITY_GROUP, id)?;
        if group["vpcId"] != vpc_id {
            return Err(invalid(format!(
                "Security group {id} and subnet {subnet_id} belong to different networks."
            )));
        }
        found.push(group);
    }
    for name in ctx.fields.values("SecurityGroup") {
        let group = all
            .iter()
            .find(|g| g["groupName"] == name.as_str() && g["vpcId"] == vpc_id)
            .ok_or_else(|| {
                Fault::bad_request(
                    "InvalidGroup.NotFound",
                    format!("The security group '{name}' does not exist in VPC '{vpc_id}'"),
                )
            })?;
        found.push(group.clone());
    }
    if found.is_empty() {
        let default = all
            .into_iter()
            .find(|g| g["groupName"] == "default" && g["vpcId"] == vpc_id)
            .ok_or_else(|| Fault::internal(format!("{vpc_id} has no default security group")))?;
        found.push(default);
    }
    found.dedup_by(|a, b| a["groupId"] == b["groupId"]);
    Ok(found)
}

pub fn run_instances(ctx: &Ctx) -> Result<Value, Fault> {
    let image_id = ctx.fields.required("ImageId")?;
    let image = images::by_id(image_id).ok_or_else(|| {
        Fault::bad_request(
            "InvalidAMIID.NotFound",
            format!("The image id '[{image_id}]' does not exist"),
        )
    })?;
    let type_name = ctx.fields.get("InstanceType").unwrap_or("m1.small");
    let kind = types::by_name(type_name)
        .ok_or_else(|| invalid(format!("Invalid value '{type_name}' for InstanceType.")))?;
    if kind.architecture != image.architecture {
        return Err(invalid(format!(
            "The architecture '{}' of the specified instance type does not match the architecture '{}' of the specified AMI.",
            kind.architecture, image.architecture
        )));
    }
    let min = ctx.fields.number("MinCount")?.unwrap_or(1);
    let max = ctx.fields.number("MaxCount")?.unwrap_or(min);
    if min < 1 || max < min {
        return Err(invalid(
            "MinCount must be at least 1 and no more than MaxCount",
        ));
    }
    if max > 20 {
        return Err(Fault::bad_request(
            "InstanceLimitExceeded",
            "You have requested more instances (more than 20) than your current instance limit of 20 allows.",
        ));
    }

    // The same client token, the same launch: answered again, not redone.
    let token = ctx.fields.get("ClientToken").unwrap_or_default();
    if !token.is_empty() {
        let earlier: Vec<Value> = ctx
            .all(&INSTANCE)?
            .into_iter()
            .filter(|i| i["clientToken"] == token)
            .collect();
        if !earlier.is_empty() {
            return Ok(reservations(earlier).swap_remove(0));
        }
    }

    let subnet = subnet_for(ctx)?;
    let subnet_id = subnet["subnetId"].as_str().unwrap_or_default().to_owned();
    let vpc_id = subnet["vpcId"].as_str().unwrap_or_default().to_owned();
    let groups = groups_for(ctx, &vpc_id, &subnet_id)?;
    let group_set: Vec<Value> = groups
        .iter()
        .map(|g| json!({"groupId": g["groupId"], "groupName": g["groupName"]}))
        .collect();
    let key = match ctx.fields.get("KeyName") {
        Some(name) => Some(keys::named(ctx, name)?.ok_or_else(|| {
            Fault::bad_request(
                "InvalidKeyPair.NotFound",
                format!("The key pair '{name}' does not exist"),
            )
        })?),
        None => None,
    };
    let user_data = ctx.fields.get("UserData").unwrap_or_default();
    if !user_data.is_empty() && crate::base64::decode(user_data).is_none() {
        return Err(invalid("Invalid BASE64 encoding of user data."));
    }
    let asked_ip = ctx
        .fields
        .get("PrivateIpAddress")
        .or(ctx.fields.get("NetworkInterface.1.PrivateIpAddress"));
    if let Some(ip) = asked_ip {
        let inside = subnet["cidrBlock"]
            .as_str()
            .and_then(Cidr::parse)
            .zip(cidr::parse_address(ip))
            .is_some_and(|(range, address)| {
                range.contains(Cidr {
                    base: address,
                    prefix: 32,
                })
            });
        if !inside || max > 1 {
            return Err(invalid(format!(
                "Address {ip} does not fall within the subnet's address range, or more than one instance was asked for"
            )));
        }
        let taken = ctx
            .all(&NETWORK_INTERFACE)?
            .iter()
            .any(|eni| eni["privateIpAddress"] == ip);
        if taken {
            return Err(Fault::bad_request(
                "InvalidIPAddress.InUse",
                format!("Address {ip} is in use."),
            ));
        }
    }
    let zone = subnet["availabilityZone"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let root_size = ctx
        .fields
        .number("BlockDeviceMapping.1.Ebs.VolumeSize")?
        .map_or(images::ROOT_SIZE, |n| n.max(1) as u64);
    let root_type = ctx
        .fields
        .get("BlockDeviceMapping.1.Ebs.VolumeType")
        .unwrap_or("gp3")
        .to_owned();
    let reservation = records::new_id("r");
    let launched = now();
    let metadata = ctx.fields.sub("MetadataOptions");
    let tags = ctx.new_tags(&INSTANCE);
    let volume_tags = super::tag_set(&ctx.fields.tags_for("volume"));
    let eni_tags = super::tag_set(&ctx.fields.tags_for("network-interface"));

    let mut made = Vec::new();
    let mut addresses: Vec<String> = Vec::new();
    for index in 0..max {
        let ip = match asked_ip {
            Some(ip) => ip.to_owned(),
            None => free_address(ctx, &subnet, &addresses)?,
        };
        addresses.push(ip.clone());
        let id = records::new_id("i");
        let eni_id = records::new_id("eni");
        let volume_id = records::new_id("vol");
        let private_dns = dns_name(&ctx.region, &ip);
        let mac = {
            let hex = &records::new_id("m")[2..];
            format!(
                "0e:{}:{}:{}:{}:{}",
                &hex[0..2],
                &hex[2..4],
                &hex[4..6],
                &hex[6..8],
                &hex[8..10]
            )
        };
        let eni = json!({
            "networkInterfaceId": eni_id,
            "subnetId": subnet_id,
            "vpcId": vpc_id,
            "availabilityZone": zone,
            "description": "",
            "ownerId": ACCOUNT,
            "requesterManaged": false,
            "status": "in-use",
            "macAddress": mac,
            "privateIpAddress": ip,
            "privateDnsName": private_dns,
            "sourceDestCheck": true,
            "groupSet": group_set,
            "attachment": {
                "attachmentId": records::new_id("eni-attach"),
                "instanceId": id,
                "instanceOwnerId": ACCOUNT,
                "deviceIndex": 0,
                "networkCardIndex": 0,
                "status": "attached",
                "attachTime": launched,
                "deleteOnTermination": true,
            },
            "privateIpAddressesSet": [{"privateIpAddress": ip, "privateDnsName": private_dns, "primary": true}],
            "ipv6AddressesSet": [],
            "interfaceType": "interface",
            "tagSet": eni_tags,
        });
        ctx.add(&NETWORK_INTERFACE, &eni_id, &eni)?;
        let volume = json!({
            "volumeId": volume_id,
            "size": root_size,
            "snapshotId": images::snapshot_id(image),
            "availabilityZone": zone,
            "status": "in-use",
            "createTime": launched,
            "attachmentSet": [{
                "volumeId": volume_id,
                "instanceId": id,
                "device": image.root_device,
                "status": "attached",
                "attachTime": launched,
                "deleteOnTermination": true,
            }],
            "volumeType": root_type,
            "iops": 3000,
            "throughput": 125,
            "encrypted": false,
            "multiAttachEnabled": false,
            "tagSet": volume_tags,
        });
        ctx.add(&VOLUME, &volume_id, &volume)?;
        let instance = json!({
            "instanceId": id,
            "imageId": image.id,
            "instanceState": state(PENDING),
            "privateDnsName": private_dns,
            "dnsName": "",
            "reason": "",
            "keyName": key.as_ref().map(|k| k["keyName"].clone()),
            "amiLaunchIndex": index,
            "productCodes": [],
            "instanceType": kind.name,
            "launchTime": launched,
            "placement": {"availabilityZone": zone, "groupName": "", "tenancy": "default"},
            "monitoring": {"state": if ctx.fields.flag("Monitoring.Enabled") == Some(true) { "enabled" } else { "disabled" }},
            "subnetId": subnet_id,
            "vpcId": vpc_id,
            "privateIpAddress": ip,
            "sourceDestCheck": true,
            "groupSet": group_set,
            "architecture": image.architecture,
            "rootDeviceType": "ebs",
            "rootDeviceName": image.root_device,
            "blockDeviceMapping": [{
                "deviceName": image.root_device,
                "ebs": {"volumeId": volume_id, "status": "attached", "attachTime": launched, "deleteOnTermination": true},
            }],
            "virtualizationType": "hvm",
            "clientToken": token,
            "tagSet": tags,
        });
        // In two parts: one is more than `json!` takes.
        let more = json!({
            "hypervisor": "xen",
            "networkInterfaceSet": [eni],
            "iamInstanceProfile": profile(ctx),
            "ebsOptimized": ctx.fields.flag("EbsOptimized").unwrap_or(false),
            "enaSupport": true,
            "cpuOptions": {
                "coreCount": kind.vcpus.div_ceil(if kind.vcpus > 1 && kind.architecture == "x86_64" { 2 } else { 1 }),
                "threadsPerCore": if kind.vcpus > 1 && kind.architecture == "x86_64" { 2 } else { 1 },
            },
            "capacityReservationSpecification": {"capacityReservationPreference": "open"},
            "hibernationOptions": {"configured": false},
            "metadataOptions": {
                "state": "applied",
                "httpTokens": metadata.get("HttpTokens").unwrap_or("required"),
                "httpPutResponseHopLimit": metadata.number("HttpPutResponseHopLimit")?.unwrap_or(2),
                "httpEndpoint": metadata.get("HttpEndpoint").unwrap_or("enabled"),
                "httpProtocolIpv6": metadata.get("HttpProtocolIpv6").unwrap_or("disabled"),
                "instanceMetadataTags": metadata.get("InstanceMetadataTags").unwrap_or("disabled"),
            },
            "enclaveOptions": {"enabled": false},
            "platformDetails": "Linux/UNIX",
            "usageOperation": "RunInstances",
            "usageOperationUpdateTime": launched,
            "privateDnsNameOptions": {
                "hostnameType": "ip-name",
                "enableResourceNameDnsARecord": false,
                "enableResourceNameDnsAAAARecord": false,
            },
            "maintenanceOptions": {"autoRecovery": "default"},
            "currentInstanceBootMode": "legacy-bios",
            "_reservation": reservation,
            "_user": image.user,
            "_key": key.as_ref().map(|k| k["_publicKey"].clone()),
            "_credits": types::credits(kind.name),
            "_attributes": {
                "disableApiTermination": ctx.fields.flag("DisableApiTermination").unwrap_or(false),
                "disableApiStop": ctx.fields.flag("DisableApiStop").unwrap_or(false),
                "instanceInitiatedShutdownBehavior":
                    ctx.fields.get("InstanceInitiatedShutdownBehavior").unwrap_or("stop"),
                "userData": user_data,
            },
        });
        let mut instance = instance;
        if let (Value::Object(fields), Value::Object(more)) = (&mut instance, more) {
            fields.extend(more);
        }
        ctx.add(&INSTANCE, &id, &instance)?;
        made.push(instance);
    }
    Ok(reservations(made).swap_remove(0))
}

/// The instance profile asked for, kept as AWS shows it.
fn profile(ctx: &Ctx) -> Value {
    let arn = ctx
        .fields
        .get("IamInstanceProfile.Arn")
        .map(str::to_owned)
        .or_else(|| {
            ctx.fields
                .get("IamInstanceProfile.Name")
                .map(|name| format!("arn:aws:iam::{ACCOUNT}:instance-profile/{name}"))
        });
    match arn {
        Some(arn) => {
            json!({"arn": arn, "id": format!("AIPA{}", &records::new_id("x")[2..19].to_ascii_uppercase())})
        }
        None => Value::Null,
    }
}

/// Instances grouped by the launch they came from, in order.
fn reservations(instances: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for instance in instances {
        let id = instance["_reservation"].clone();
        match out.iter_mut().find(|r| r["reservationId"] == id) {
            Some(r) => r["instancesSet"]
                .as_array_mut()
                .expect("a list")
                .push(instance),
            None => out.push(json!({
                "reservationId": id,
                "ownerId": ACCOUNT,
                "groupSet": [],
                "instancesSet": [instance],
            })),
        }
    }
    out
}

/// The instances a request names in `InstanceId.N`, each checked.
fn named(ctx: &Ctx) -> Result<Vec<Value>, Fault> {
    let ids = ctx.fields.values("InstanceId");
    if ids.is_empty() {
        return Err(Fault::bad_request(
            "MissingParameter",
            "The request must contain the parameter InstanceId",
        ));
    }
    let all = ctx.all(&INSTANCE)?;
    let missing: Vec<&String> = ids
        .iter()
        .filter(|id| !all.iter().any(|i| i["instanceId"] == **id))
        .collect();
    if !missing.is_empty() {
        return Err(not_found(&missing));
    }
    Ok(ids
        .iter()
        .filter_map(|id| all.iter().find(|i| i["instanceId"] == *id).cloned())
        .collect())
}

fn not_found(ids: &[&String]) -> Fault {
    if let Some(bad) = ids.iter().find(|id| !id.starts_with("i-")) {
        return Fault::bad_request(
            "InvalidInstanceID.Malformed",
            format!("Invalid id: \"{bad}\""),
        );
    }
    let list: Vec<&str> = ids.iter().map(|s| s.as_str()).collect();
    let message = if list.len() == 1 {
        format!("The instance ID '{}' does not exist", list[0])
    } else {
        format!("The instance IDs '{}' do not exist", list.join(", "))
    };
    Fault::bad_request("InvalidInstanceID.NotFound", message)
}

const ALIASES: &[(&str, &str)] = &[
    ("instance-state-name", "instanceState.name"),
    ("instance-state-code", "instanceState.code"),
    ("availability-zone", "placement.availabilityZone"),
    ("tenancy", "placement.tenancy"),
    ("instance.group-id", "groupSet.groupId"),
    ("instance.group-name", "groupSet.groupName"),
    ("group-id", "groupSet.groupId"),
    ("group-name", "groupSet.groupName"),
    ("reservation-id", "_reservation"),
    ("ip-address", "ipAddress"),
    ("dns-name", "dnsName"),
    (
        "network-interface.network-interface-id",
        "networkInterfaceSet.networkInterfaceId",
    ),
    (
        "network-interface.subnet-id",
        "networkInterfaceSet.subnetId",
    ),
    ("network-interface.vpc-id", "networkInterfaceSet.vpcId"),
    (
        "network-interface.addresses.private-ip-address",
        "networkInterfaceSet.privateIpAddress",
    ),
    (
        "block-device-mapping.volume-id",
        "blockDeviceMapping.ebs.volumeId",
    ),
    ("iam-instance-profile.arn", "iamInstanceProfile.arn"),
    ("monitoring-state", "monitoring.state"),
    ("metadata-options.http-tokens", "metadataOptions.httpTokens"),
];

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    let ids = ctx.fields.values("InstanceId");
    let all = ctx.all(&INSTANCE)?;
    let missing: Vec<&String> = ids
        .iter()
        .filter(|id| !all.iter().any(|i| i["instanceId"] == **id))
        .collect();
    if !missing.is_empty() {
        return Err(not_found(&missing));
    }
    let filters = ctx.fields.filters();
    let found: Vec<Value> = all
        .into_iter()
        .filter(|i| ids.is_empty() || ids.iter().any(|id| i["instanceId"] == *id))
        .filter(|i| filters::matches(i, &filters, ALIASES))
        .collect();
    let (page, next) = page(ctx, found)?;
    Ok(json!({ "reservationSet": reservations(page), "nextToken": next }))
}

/// Moves each named instance on to `to` where `from` allows, and answers
/// with their states before and after.
fn change(
    ctx: &Ctx,
    allowed: impl Fn(&str) -> Result<Option<&'static str>, String>,
    edit: impl Fn(&mut Value),
) -> Result<Value, Fault> {
    let instances = named(ctx)?;
    let mut moves = Vec::new();
    for instance in &instances {
        let id = instance["instanceId"].as_str().unwrap_or_default();
        let to = allowed(state_of(instance)).map_err(|why| {
            Fault::bad_request(
                "IncorrectInstanceState",
                format!("The instance '{id}' {why}"),
            )
        })?;
        moves.push(to);
    }
    let mut out = Vec::new();
    for (mut instance, to) in instances.into_iter().zip(moves) {
        let id = instance["instanceId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let before = instance["instanceState"].clone();
        if let Some(to) = to {
            instance["instanceState"] = state(to);
            edit(&mut instance);
            ctx.put(&id, &instance)?;
        }
        out.push(json!({
            "instanceId": id,
            "currentState": instance["instanceState"],
            "previousState": before,
        }));
    }
    Ok(json!({ "instancesSet": out }))
}

/// `User initiated (2024-01-01 10:00:00 GMT)`.
fn initiated() -> String {
    let at = crate::clock::iso8601(crate::clock::now());
    format!(
        "User initiated ({} GMT)",
        at.replace('T', " ")
            .trim_end_matches('Z')
            .split('.')
            .next()
            .unwrap_or_default()
    )
}

pub fn start(ctx: &Ctx) -> Result<Value, Fault> {
    change(
        ctx,
        |from| match from {
            STOPPED => Ok(Some(PENDING)),
            PENDING | RUNNING => Ok(None),
            _ => Err("is not in a state from which it can be started.".into()),
        },
        |instance| {
            instance["stateReason"] = Value::Null;
            instance["reason"] = json!("");
        },
    )
}

pub fn stop(ctx: &Ctx) -> Result<Value, Fault> {
    for instance in named(ctx)? {
        if instance["_attributes"]["disableApiStop"] == true {
            return Err(Fault::bad_request(
                "OperationNotPermitted",
                format!(
                    "The instance '{}' may not be stopped. Modify its 'disableApiStop' instance attribute and try again.",
                    instance["instanceId"].as_str().unwrap_or_default()
                ),
            ));
        }
    }
    change(
        ctx,
        |from| match from {
            PENDING | RUNNING => Ok(Some(STOPPING)),
            STOPPING | STOPPED => Ok(None),
            _ => Err("is not in a state from which it can be stopped.".into()),
        },
        |instance| {
            instance["reason"] = json!(initiated());
            instance["stateReason"] = json!({
                "code": "Client.UserInitiatedShutdown",
                "message": "Client.UserInitiatedShutdown: User initiated shutdown",
            });
        },
    )
}

pub fn terminate(ctx: &Ctx) -> Result<Value, Fault> {
    for instance in named(ctx)? {
        if instance["_attributes"]["disableApiTermination"] == true {
            return Err(Fault::bad_request(
                "OperationNotPermitted",
                format!(
                    "The instance '{}' may not be terminated. Modify its 'disableApiTermination' instance attribute and try again.",
                    instance["instanceId"].as_str().unwrap_or_default()
                ),
            ));
        }
    }
    change(
        ctx,
        |from| match from {
            SHUTTING_DOWN | TERMINATED => Ok(None),
            _ => Ok(Some(SHUTTING_DOWN)),
        },
        |instance| {
            instance["reason"] = json!(initiated());
            instance["stateReason"] = json!({
                "code": "Client.UserInitiatedShutdown",
                "message": "Client.UserInitiatedShutdown: User initiated shutdown",
            });
        },
    )
}

pub fn reboot(ctx: &Ctx) -> Result<Value, Fault> {
    let instances = named(ctx)?;
    for instance in &instances {
        if state_of(instance) != RUNNING {
            return Err(Fault::bad_request(
                "IncorrectInstanceState",
                format!(
                    "The instance '{}' is not in the 'running' state.",
                    instance["instanceId"].as_str().unwrap_or_default()
                ),
            ));
        }
    }
    for mut instance in instances {
        instance["_reboot"] = json!(true);
        let id = instance["instanceId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        ctx.put(&id, &instance)?;
    }
    Ok(done())
}

pub fn describe_status(ctx: &Ctx) -> Result<Value, Fault> {
    let ids = ctx.fields.values("InstanceId");
    let all = ctx.all(&INSTANCE)?;
    let missing: Vec<&String> = ids
        .iter()
        .filter(|id| !all.iter().any(|i| i["instanceId"] == **id))
        .collect();
    if !missing.is_empty() {
        return Err(not_found(&missing));
    }
    let every = ctx.fields.flag("IncludeAllInstances") == Some(true);
    let filters = ctx.fields.filters();
    let found: Vec<Value> = all
        .iter()
        .filter(|i| ids.is_empty() || ids.iter().any(|id| i["instanceId"] == *id))
        .filter(|i| every || state_of(i) == RUNNING)
        .map(|i| {
            let status = match state_of(i) {
                RUNNING => "ok",
                PENDING => "initializing",
                _ => "not-applicable",
            };
            let check = |name: &str| {
                json!({
                    "status": status,
                    "details": [{"name": name, "status": if status == "ok" { "passed" } else { "initializing" }}],
                })
            };
            json!({
                "instanceId": i["instanceId"],
                "availabilityZone": i["placement"]["availabilityZone"],
                "instanceState": i["instanceState"],
                "systemStatus": check("reachability"),
                "instanceStatus": check("reachability"),
                "attachedEbsStatus": {"status": status},
                "eventsSet": [],
            })
        })
        .filter(|s| {
            filters::matches(
                s,
                &filters,
                &[
                    ("instance-state-name", "instanceState.name"),
                    ("instance-state-code", "instanceState.code"),
                    ("instance-status.status", "instanceStatus.status"),
                    ("system-status.status", "systemStatus.status"),
                ],
            )
        })
        .collect();
    let (page, next) = page(ctx, found)?;
    Ok(json!({ "instanceStatusSet": page, "nextToken": next }))
}

/// One instance, named by `InstanceId`.
fn one(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("InstanceId")?;
    ctx.all(&INSTANCE)?
        .into_iter()
        .find(|i| i["instanceId"] == id)
        .ok_or_else(|| not_found(&[&id.to_owned()]))
}

pub fn describe_attribute(ctx: &Ctx) -> Result<Value, Fault> {
    let instance = one(ctx)?;
    let attribute = ctx.fields.required("Attribute")?;
    let attributes = &instance["_attributes"];
    let value = |v: &Value| json!({"value": v});
    let shown = match attribute {
        "instanceType" => value(&instance["instanceType"]),
        "userData" => {
            let data = attributes["userData"].as_str().unwrap_or_default();
            if data.is_empty() {
                json!({})
            } else {
                value(&json!(data))
            }
        }
        "disableApiTermination" => value(&attributes["disableApiTermination"]),
        "disableApiStop" => value(&attributes["disableApiStop"]),
        "instanceInitiatedShutdownBehavior" => {
            value(&attributes["instanceInitiatedShutdownBehavior"])
        }
        "rootDeviceName" => value(&instance["rootDeviceName"]),
        "sourceDestCheck" => value(&instance["sourceDestCheck"]),
        "ebsOptimized" => value(&instance["ebsOptimized"]),
        "enaSupport" => value(&instance["enaSupport"]),
        "sriovNetSupport" => json!({}),
        "kernel" | "ramdisk" => json!({}),
        "productCodes" => json!([]),
        "blockDeviceMapping" => instance["blockDeviceMapping"].clone(),
        "groupSet" => instance["groupSet"].clone(),
        other => {
            return Err(invalid(format!(
                "Value ({other}) for parameter attribute is invalid. Unknown attribute."
            )));
        }
    };
    Ok(json!({ "instanceId": instance["instanceId"], attribute: shown }))
}

pub fn modify_attribute(ctx: &Ctx) -> Result<Value, Fault> {
    let mut instance = one(ctx)?;
    let id = instance["instanceId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    // Either `InstanceType.Value=…`, or `Attribute=instanceType&Value=…`.
    let asked = |name: &str| {
        ctx.fields
            .get(&format!("{name}.Value"))
            .map(str::to_owned)
            .or_else(|| {
                let mut lower = name.to_owned();
                lower[..1].make_ascii_lowercase();
                (ctx.fields.get("Attribute") == Some(lower.as_str()))
                    .then(|| ctx.fields.get("Value").map(str::to_owned))
                    .flatten()
            })
    };
    let stopped = state_of(&instance) == STOPPED;
    let must_be_stopped = || {
        if stopped {
            Ok(())
        } else {
            Err(Fault::bad_request(
                "IncorrectInstanceState",
                format!("The instance '{id}' is not in the 'stopped' state."),
            ))
        }
    };
    if let Some(name) = asked("InstanceType") {
        must_be_stopped()?;
        let kind = types::by_name(&name)
            .ok_or_else(|| invalid(format!("Invalid value '{name}' for InstanceType.")))?;
        if Some(kind.architecture) != instance["architecture"].as_str() {
            return Err(invalid(format!(
                "The instance type '{name}' doesn't run images of this instance's architecture"
            )));
        }
        instance["instanceType"] = json!(name);
        instance["_resize"] = json!(true);
        instance["_credits"] = json!(types::credits(&name));
    }
    if let Some(data) = asked("UserData") {
        must_be_stopped()?;
        instance["_attributes"]["userData"] = json!(data);
    }
    for (name, field) in [
        ("DisableApiTermination", "disableApiTermination"),
        ("DisableApiStop", "disableApiStop"),
    ] {
        if let Some(value) = asked(name) {
            instance["_attributes"][field] = json!(value.eq_ignore_ascii_case("true"));
        }
    }
    if let Some(value) = asked("InstanceInitiatedShutdownBehavior") {
        if !matches!(value.as_str(), "stop" | "terminate") {
            return Err(invalid(format!(
                "Value ({value}) for parameter instanceInitiatedShutdownBehavior is invalid"
            )));
        }
        instance["_attributes"]["instanceInitiatedShutdownBehavior"] = json!(value);
    }
    for (name, field) in [
        ("SourceDestCheck", "sourceDestCheck"),
        ("EbsOptimized", "ebsOptimized"),
    ] {
        if let Some(value) = asked(name) {
            instance[field] = json!(value.eq_ignore_ascii_case("true"));
        }
    }
    let groups = ctx.fields.values("GroupId");
    if !groups.is_empty() {
        let mut set = Vec::new();
        for group in &groups {
            let found = ctx.find(&SECURITY_GROUP, group)?;
            if found["vpcId"] != instance["vpcId"] {
                return Err(invalid(format!("Security group {group} is in another VPC")));
            }
            set.push(json!({"groupId": found["groupId"], "groupName": found["groupName"]}));
        }
        instance["groupSet"] = json!(set);
        if let Some(eni) = instance["networkInterfaceSet"].get_mut(0) {
            eni["groupSet"] = json!(set);
            let eni_id = eni["networkInterfaceId"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if let Ok(mut record) = ctx.find(&NETWORK_INTERFACE, &eni_id) {
                record["groupSet"] = json!(set);
                ctx.put(&eni_id, &record)?;
            }
        }
    }
    ctx.put(&id, &instance)?;
    Ok(done())
}

pub fn modify_metadata_options(ctx: &Ctx) -> Result<Value, Fault> {
    let mut instance = one(ctx)?;
    let id = instance["instanceId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let options = &mut instance["metadataOptions"];
    for (param, field) in [
        ("HttpTokens", "httpTokens"),
        ("HttpEndpoint", "httpEndpoint"),
        ("HttpProtocolIpv6", "httpProtocolIpv6"),
        ("InstanceMetadataTags", "instanceMetadataTags"),
    ] {
        if let Some(value) = ctx.fields.get(param) {
            options[field] = json!(value);
        }
    }
    if let Some(limit) = ctx.fields.number("HttpPutResponseHopLimit")? {
        options["httpPutResponseHopLimit"] = json!(limit);
    }
    let shown = options.clone();
    ctx.put(&id, &instance)?;
    Ok(json!({"instanceId": id, "instanceMetadataOptions": shown}))
}

pub fn describe_credits(ctx: &Ctx) -> Result<Value, Fault> {
    let ids = ctx.fields.values("InstanceId");
    let instances = if ids.is_empty() {
        ctx.all(&INSTANCE)?
    } else {
        named(ctx)?
    };
    let found: Vec<Value> = instances
        .iter()
        .filter(|i| types::burstable(i["instanceType"].as_str().unwrap_or_default()))
        .map(|i| json!({"instanceId": i["instanceId"], "cpuCredits": i["_credits"]}))
        .collect();
    let (page, next) = page(ctx, found)?;
    Ok(json!({ "instanceCreditSpecificationSet": page, "nextToken": next }))
}

pub fn modify_credits(ctx: &Ctx) -> Result<Value, Fault> {
    let mut done_ids = Vec::new();
    for asked in ctx.fields.list("InstanceCreditSpecification") {
        let id = asked.required("InstanceId")?;
        let credits = asked.required("CpuCredits")?;
        if !matches!(credits, "standard" | "unlimited") {
            return Err(invalid(format!(
                "Value ({credits}) for CpuCredits is invalid"
            )));
        }
        let mut instance = ctx
            .all(&INSTANCE)?
            .into_iter()
            .find(|i| i["instanceId"] == id)
            .ok_or_else(|| not_found(&[&id.to_owned()]))?;
        instance["_credits"] = json!(credits);
        ctx.put(id, &instance)?;
        done_ids.push(json!({"instanceId": id}));
    }
    Ok(json!({
        "successfulInstanceCreditSpecificationSet": done_ids,
        "unsuccessfulInstanceCreditSpecificationSet": [],
    }))
}

pub fn describe_volumes(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(ctx, &VOLUME, "VolumeId", &[], |v| v)
}

/// Which instance an ID names, for `GetConsoleOutput`.
pub fn for_console(ctx: &Ctx) -> Result<Value, Fault> {
    one(ctx)
}
