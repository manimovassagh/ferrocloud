//! Security groups and their rules, kept (not enforced).
//!
//! Each rule is kept on its own, with one peer (a range, a group or a
//! prefix list) and its own `sgr-` ID, as `DescribeSecurityGroupRules`
//! lists them. `DescribeSecurityGroups` groups them back into
//! `ipPermissions` by protocol and ports, as EC2 does.

use serde_json::{Map, Value, json};

use super::cidr::Cidr;
use super::input::Fields;
use super::{
    Ctx, NETWORK_INTERFACE, SECURITY_GROUP, VPC, defaults, done, filters, invalid, not_found, page,
    records, tag_set,
};
use crate::ACCOUNT;
use crate::protocol::Fault;

/// The default group every VPC comes with: in from itself, out anywhere.
pub fn make_default(ctx: &Ctx, vpc_id: &str) -> Result<Value, Fault> {
    let id = records::new_id("sg");
    let mut group = group(
        ctx,
        &id,
        "default",
        "default VPC security group",
        vpc_id,
        json!([]),
    );
    group["_rules"] = json!([
        rule(
            false,
            "-1",
            -1,
            -1,
            Peer::Group(id.clone()),
            None,
            json!([])
        ),
        rule(
            true,
            "-1",
            -1,
            -1,
            Peer::V4("0.0.0.0/0".into()),
            None,
            json!([])
        ),
    ]);
    ctx.add(&SECURITY_GROUP, &id, &group)?;
    Ok(group)
}

fn group(ctx: &Ctx, id: &str, name: &str, description: &str, vpc_id: &str, tags: Value) -> Value {
    json!({
        "ownerId": ACCOUNT,
        "groupId": id,
        "groupName": name,
        "groupDescription": description,
        "vpcId": vpc_id,
        "securityGroupArn": ctx.arn("security-group", id),
        "tagSet": tags,
        "_rules": [],
    })
}

/// Who a rule lets in, or out to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Peer {
    V4(String),
    V6(String),
    Group(String),
    PrefixList(String),
}

fn rule(
    egress: bool,
    protocol: &str,
    from: i64,
    to: i64,
    peer: Peer,
    description: Option<&str>,
    tags: Value,
) -> Value {
    let mut rule = json!({
        "securityGroupRuleId": records::new_id("sgr"),
        "isEgress": egress,
        "ipProtocol": protocol,
        "fromPort": from,
        "toPort": to,
    });
    match peer {
        Peer::V4(cidr) => rule["cidrIpv4"] = json!(cidr),
        Peer::V6(cidr) => rule["cidrIpv6"] = json!(cidr),
        Peer::Group(id) => rule["referencedGroupInfo"] = json!({"groupId": id, "userId": ACCOUNT}),
        Peer::PrefixList(id) => rule["prefixListId"] = json!(id),
    }
    if let Some(description) = description {
        rule["description"] = json!(description);
    }
    rule["tagSet"] = tags;
    rule
}

fn peer_of(rule: &Value) -> Option<Peer> {
    if let Some(c) = rule["cidrIpv4"].as_str() {
        return Some(Peer::V4(c.to_owned()));
    }
    if let Some(c) = rule["cidrIpv6"].as_str() {
        return Some(Peer::V6(c.to_owned()));
    }
    if let Some(g) = rule["referencedGroupInfo"]["groupId"].as_str() {
        return Some(Peer::Group(g.to_owned()));
    }
    rule["prefixListId"]
        .as_str()
        .map(|p| Peer::PrefixList(p.to_owned()))
}

/// Whether two rules are the same rule: same direction, protocol, ports
/// and peer.
fn same(a: &Value, b: &Value) -> bool {
    ["isEgress", "ipProtocol", "fromPort", "toPort"]
        .iter()
        .all(|f| a[*f] == b[*f])
        && peer_of(a) == peer_of(b)
}

fn rules(group: &Value) -> Vec<Value> {
    group["_rules"].as_array().cloned().unwrap_or_default()
}

/// A group as `DescribeSecurityGroups` shows it, its rules gathered into
/// `ipPermissions` and `ipPermissionsEgress`.
fn show(mut group: Value) -> Value {
    let all = rules(&group);
    for (field, egress) in [("ipPermissions", false), ("ipPermissionsEgress", true)] {
        let mut permissions: Vec<Value> = Vec::new();
        for rule in all.iter().filter(|r| r["isEgress"] == egress) {
            let key = |p: &Value| {
                p["ipProtocol"] == rule["ipProtocol"]
                    && p["_from"] == rule["fromPort"]
                    && p["_to"] == rule["toPort"]
            };
            let i = match permissions.iter().position(key) {
                Some(i) => i,
                None => {
                    let mut permission = Map::new();
                    permission.insert("ipProtocol".into(), rule["ipProtocol"].clone());
                    // All traffic has no ports to show.
                    if rule["ipProtocol"] != "-1" {
                        permission.insert("fromPort".into(), rule["fromPort"].clone());
                        permission.insert("toPort".into(), rule["toPort"].clone());
                    }
                    for list in ["groups", "ipRanges", "ipv6Ranges", "prefixListIds"] {
                        permission.insert(list.into(), json!([]));
                    }
                    permission.insert("_from".into(), rule["fromPort"].clone());
                    permission.insert("_to".into(), rule["toPort"].clone());
                    permissions.push(Value::Object(permission));
                    permissions.len() - 1
                }
            };
            let described = |mut entry: Value| {
                if let Some(d) = rule["description"].as_str() {
                    entry["description"] = json!(d);
                }
                entry
            };
            let (list, entry) = match peer_of(rule) {
                Some(Peer::V4(c)) => ("ipRanges", json!({"cidrIp": c})),
                Some(Peer::V6(c)) => ("ipv6Ranges", json!({"cidrIpv6": c})),
                Some(Peer::Group(g)) => ("groups", json!({"groupId": g, "userId": ACCOUNT})),
                Some(Peer::PrefixList(p)) => ("prefixListIds", json!({"prefixListId": p})),
                None => continue,
            };
            if let Some(items) = permissions[i][list].as_array_mut() {
                items.push(described(entry));
            }
        }
        group[field] = json!(permissions);
    }
    group
}

/// A rule as `DescribeSecurityGroupRules` shows it.
fn show_rule(ctx: &Ctx, group_id: &str, rule: &Value) -> Value {
    let mut shown = json!({
        "securityGroupRuleId": rule["securityGroupRuleId"],
        "groupId": group_id,
        "groupOwnerId": ACCOUNT,
    });
    if let (Value::Object(out), Value::Object(fields)) = (&mut shown, rule) {
        for (k, v) in fields {
            out.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    let id = rule["securityGroupRuleId"].as_str().unwrap_or_default();
    shown["securityGroupRuleArn"] = json!(ctx.arn("security-group-rule", id));
    shown
}

/// The group a request names by `GroupId` or, in the default VPC,
/// `GroupName`.
fn named(ctx: &Ctx) -> Result<Value, Fault> {
    if let Some(id) = ctx.fields.get("GroupId") {
        return ctx.find(&SECURITY_GROUP, id);
    }
    let name = ctx.fields.required("GroupName")?;
    let vpc = defaults::default_vpc_id(ctx)?.unwrap_or_default();
    ctx.all(&SECURITY_GROUP)?
        .into_iter()
        .find(|g| g["groupName"] == name && g["vpcId"] == vpc)
        .ok_or_else(|| {
            Fault::bad_request(
                "InvalidGroup.NotFound",
                format!("The security group '{name}' does not exist in default VPC '{vpc}'"),
            )
        })
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let name = ctx.fields.required("GroupName")?;
    let description = ctx.fields.required("GroupDescription")?;
    if name.starts_with("sg-") {
        return Err(invalid("Group names may not be in the format sg-*."));
    }
    if name.len() > 255 || description.len() > 255 {
        return Err(invalid(
            "Group names and descriptions may be at most 255 characters",
        ));
    }
    let vpc_id = match ctx.fields.get("VpcId") {
        Some(id) => ctx.find(&VPC, id)?["vpcId"]
            .as_str()
            .unwrap_or(id)
            .to_owned(),
        None => defaults::default_vpc_id(ctx)?.ok_or_else(|| {
            Fault::bad_request("VPCIdNotSpecified", "No default VPC for this user")
        })?,
    };
    let taken = ctx
        .all(&SECURITY_GROUP)?
        .iter()
        .any(|g| g["groupName"] == name && g["vpcId"] == vpc_id);
    if taken {
        return Err(Fault::bad_request(
            "InvalidGroup.Duplicate",
            format!("The security group '{name}' already exists for VPC '{vpc_id}'"),
        ));
    }
    let id = records::new_id("sg");
    let tags = ctx.new_tags(&SECURITY_GROUP);
    let mut new = group(ctx, &id, name, description, &vpc_id, tags.clone());
    new["_rules"] = json!([rule(
        true,
        "-1",
        -1,
        -1,
        Peer::V4("0.0.0.0/0".into()),
        None,
        json!([])
    )]);
    ctx.add(&SECURITY_GROUP, &id, &new)?;
    Ok(json!({
        "groupId": id,
        "tagSet": tags,
        "securityGroupArn": new["securityGroupArn"],
    }))
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    let ids = ctx.fields.values("GroupId");
    let names = ctx.fields.values("GroupName");
    let all = ctx.all(&SECURITY_GROUP)?;
    if let Some(missing) = ids
        .iter()
        .find(|id| !all.iter().any(|g| g["groupId"] == **id))
    {
        return Err(not_found(&SECURITY_GROUP, missing));
    }
    if let Some(missing) = names
        .iter()
        .find(|n| !all.iter().any(|g| g["groupName"] == **n))
    {
        let vpc = defaults::default_vpc_id(ctx)?.unwrap_or_default();
        return Err(Fault::bad_request(
            "InvalidGroup.NotFound",
            format!("The security group '{missing}' does not exist in default VPC '{vpc}'"),
        ));
    }
    let filters = ctx.fields.filters();
    let aliases = [
        ("description", "groupDescription"),
        ("ip-permission.cidr", "ipPermissions.ipRanges.cidrIp"),
        (
            "ip-permission.ipv6-cidr",
            "ipPermissions.ipv6Ranges.cidrIpv6",
        ),
        ("ip-permission.from-port", "ipPermissions.fromPort"),
        ("ip-permission.to-port", "ipPermissions.toPort"),
        ("ip-permission.protocol", "ipPermissions.ipProtocol"),
        ("ip-permission.group-id", "ipPermissions.groups.groupId"),
        (
            "egress.ip-permission.cidr",
            "ipPermissionsEgress.ipRanges.cidrIp",
        ),
        (
            "egress.ip-permission.from-port",
            "ipPermissionsEgress.fromPort",
        ),
        ("egress.ip-permission.to-port", "ipPermissionsEgress.toPort"),
        (
            "egress.ip-permission.protocol",
            "ipPermissionsEgress.ipProtocol",
        ),
        (
            "egress.ip-permission.group-id",
            "ipPermissionsEgress.groups.groupId",
        ),
    ];
    let matching: Vec<Value> = all
        .into_iter()
        .filter(|g| {
            (ids.is_empty() || ids.iter().any(|id| g["groupId"] == *id))
                && (names.is_empty() || names.iter().any(|n| g["groupName"] == *n))
        })
        .map(show)
        .filter(|g| filters::matches(g, &filters, &aliases))
        .collect();
    let (page, next) = page(ctx, matching)?;
    Ok(json!({ "securityGroupInfo": page, "nextToken": next }))
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let group = named(ctx)?;
    let id = group["groupId"].as_str().unwrap_or_default().to_owned();
    if group["groupName"] == "default" {
        return Err(Fault::bad_request(
            "CannotDelete",
            format!("the specified group: \"{id}\" name: \"default\" cannot be deleted by a user"),
        ));
    }
    let referenced = ctx.all(&SECURITY_GROUP)?.iter().any(|other| {
        other["groupId"] != id.as_str()
            && rules(other)
                .iter()
                .any(|r| r["referencedGroupInfo"]["groupId"] == id.as_str())
    }) || ctx.all(&NETWORK_INTERFACE)?.iter().any(|eni| {
        eni["groupSet"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|g| g["groupId"] == id.as_str())
    });
    if referenced {
        return Err(super::in_use(format!(
            "resource {id} has a dependent object"
        )));
    }
    ctx.remove(&id)?;
    Ok(json!({"return": true, "groupId": id}))
}

/// The rules a request's permissions describe: `IpPermissions.N`, or the
/// older fields at the top (`IpProtocol`, `CidrIp`…).
fn asked_rules(ctx: &Ctx, group_id: &str, egress: bool) -> Result<Vec<Value>, Fault> {
    let tags = tag_set(&ctx.fields.tags_for("security-group-rule"));
    let mut permissions = ctx.fields.list("IpPermissions");
    if permissions.is_empty() && ctx.fields.get("IpProtocol").is_some() {
        permissions.push(ctx.fields.clone());
    }
    let mut out = Vec::new();
    for permission in permissions {
        let (protocol, from, to) = ports(&permission)?;
        let mut peers: Vec<(Peer, Option<String>)> = Vec::new();
        for range in permission.list("IpRanges") {
            let cidr = range.required("CidrIp")?;
            check_cidr(cidr)?;
            peers.push((
                Peer::V4(cidr.to_owned()),
                range.get("Description").map(str::to_owned),
            ));
        }
        for range in permission.list("Ipv6Ranges") {
            let cidr = range.required("CidrIpv6")?;
            peers.push((
                Peer::V6(cidr.to_owned()),
                range.get("Description").map(str::to_owned),
            ));
        }
        for pair in permission
            .list("Groups")
            .into_iter()
            .chain(permission.list("UserIdGroupPairs"))
        {
            let id = match (pair.get("GroupId"), pair.get("GroupName")) {
                (Some(id), _) => ctx.find(&SECURITY_GROUP, id)?["groupId"].clone(),
                (None, Some(name)) => {
                    let found = ctx
                        .all(&SECURITY_GROUP)?
                        .into_iter()
                        .find(|g| g["groupName"] == name)
                        .ok_or_else(|| not_found(&SECURITY_GROUP, name))?;
                    found["groupId"].clone()
                }
                (None, None) => json!(group_id),
            };
            let id = id.as_str().unwrap_or_default().to_owned();
            peers.push((Peer::Group(id), pair.get("Description").map(str::to_owned)));
        }
        for list in permission.list("PrefixListIds") {
            let id = list.required("PrefixListId")?;
            peers.push((
                Peer::PrefixList(id.to_owned()),
                list.get("Description").map(str::to_owned),
            ));
        }
        if let Some(cidr) = permission.get("CidrIp") {
            check_cidr(cidr)?;
            peers.push((Peer::V4(cidr.to_owned()), None));
        }
        if let Some(name) = permission.get("SourceSecurityGroupName") {
            let found = ctx
                .all(&SECURITY_GROUP)?
                .into_iter()
                .find(|g| g["groupName"] == name)
                .ok_or_else(|| not_found(&SECURITY_GROUP, name))?;
            peers.push((
                Peer::Group(found["groupId"].as_str().unwrap_or_default().to_owned()),
                None,
            ));
        }
        if peers.is_empty() {
            return Err(Fault::bad_request(
                "MissingParameter",
                "The request must contain the parameter ipPermissions with a source or destination",
            ));
        }
        for (peer, description) in peers {
            out.push(rule(
                egress,
                &protocol,
                from,
                to,
                peer,
                description.as_deref(),
                tags.clone(),
            ));
        }
    }
    if out.is_empty() {
        return Err(Fault::bad_request(
            "MissingParameter",
            "The request must contain the parameter ipPermissions",
        ));
    }
    Ok(out)
}

fn check_cidr(cidr: &str) -> Result<(), Fault> {
    Cidr::parse(cidr)
        .map(drop)
        .ok_or_else(|| invalid(format!("CIDR block {cidr} is malformed")))
}

/// A permission's protocol, as EC2 keeps it, and its ports.
fn ports(permission: &Fields) -> Result<(String, i64, i64), Fault> {
    let asked = permission
        .get("IpProtocol")
        .unwrap_or("-1")
        .to_ascii_lowercase();
    let protocol = match asked.as_str() {
        "-1" | "all" => "-1",
        "tcp" | "6" => "tcp",
        "udp" | "17" => "udp",
        "icmp" | "1" => "icmp",
        "icmpv6" | "58" => "58",
        other if other.parse::<u8>().is_ok() => other,
        other => {
            return Err(invalid(format!(
                "Invalid value '{other}' for IP protocol. Unknown protocol."
            )));
        }
    }
    .to_owned();
    let from = permission.number("FromPort")?;
    let to = permission.number("ToPort")?;
    let (from, to) = match protocol.as_str() {
        "-1" => (-1, -1),
        "tcp" | "udp" => match (from, to) {
            (Some(from), Some(to))
                if (0..=65535).contains(&from) && (from..=65535).contains(&to) =>
            {
                (from, to)
            }
            _ => {
                return Err(invalid(
                    "Invalid value 'Must specify both from and to ports with TCP/UDP.' for portRange",
                ));
            }
        },
        _ => (from.unwrap_or(-1), to.unwrap_or(-1)),
    };
    Ok((protocol, from, to))
}

/// `AuthorizeSecurityGroupIngress`, or `…Egress` when `egress`.
pub fn authorize(ctx: &Ctx, egress: bool) -> Result<Value, Fault> {
    let mut group = named(ctx)?;
    let id = group["groupId"].as_str().unwrap_or_default().to_owned();
    let asked = asked_rules(ctx, &id, egress)?;
    let mut all = rules(&group);
    for new in &asked {
        if all.iter().any(|old| same(old, new)) {
            return Err(Fault::bad_request(
                "InvalidPermission.Duplicate",
                format!(
                    "the specified rule \"{}\" already exists",
                    describe_rule(new)
                ),
            ));
        }
    }
    all.extend(asked.iter().cloned());
    group["_rules"] = json!(all);
    ctx.put(&id, &group)?;
    let shown: Vec<Value> = asked.iter().map(|r| show_rule(ctx, &id, r)).collect();
    Ok(json!({"return": true, "securityGroupRuleSet": shown}))
}

/// A rule as EC2's duplicate error words it.
fn describe_rule(rule: &Value) -> String {
    let peer = match peer_of(rule) {
        Some(Peer::V4(c) | Peer::V6(c) | Peer::Group(c) | Peer::PrefixList(c)) => c,
        None => String::new(),
    };
    let protocol = rule["ipProtocol"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_uppercase();
    format!(
        "peer: {peer}, {protocol}, from port: {}, to port: {}, ALLOW",
        rule["fromPort"], rule["toPort"]
    )
}

/// `RevokeSecurityGroupIngress`, or `…Egress` when `egress`: by the
/// rules' IDs, or by the permissions they were made with.
pub fn revoke(ctx: &Ctx, egress: bool) -> Result<Value, Fault> {
    let mut group = named(ctx)?;
    let id = group["groupId"].as_str().unwrap_or_default().to_owned();
    let mut all = rules(&group);
    let rule_ids = ctx.fields.values("SecurityGroupRuleId");
    if rule_ids.is_empty() {
        for asked in asked_rules(ctx, &id, egress)? {
            let Some(i) = all.iter().position(|r| same(r, &asked)) else {
                return Err(no_rule());
            };
            all.remove(i);
        }
    } else {
        for rule_id in &rule_ids {
            let Some(i) = all
                .iter()
                .position(|r| r["securityGroupRuleId"] == *rule_id && r["isEgress"] == egress)
            else {
                return Err(Fault::bad_request(
                    "InvalidSecurityGroupRuleId.NotFound",
                    format!("The security group rule ID '{rule_id}' does not exist"),
                ));
            };
            all.remove(i);
        }
    }
    group["_rules"] = json!(all);
    ctx.put(&id, &group)?;
    Ok(done())
}

fn no_rule() -> Fault {
    Fault::bad_request(
        "InvalidPermission.NotFound",
        "The specified rule does not exist in this security group.",
    )
}

pub fn describe_rules(ctx: &Ctx) -> Result<Value, Fault> {
    let ids = ctx.fields.values("SecurityGroupRuleId");
    let filters = ctx.fields.filters();
    let mut all = Vec::new();
    for group in ctx.all(&SECURITY_GROUP)? {
        let group_id = group["groupId"].as_str().unwrap_or_default().to_owned();
        for rule in rules(&group) {
            all.push(show_rule(ctx, &group_id, &rule));
        }
    }
    if let Some(missing) = ids
        .iter()
        .find(|id| !all.iter().any(|r| r["securityGroupRuleId"] == **id))
    {
        return Err(Fault::bad_request(
            "InvalidSecurityGroupRuleId.NotFound",
            format!("The security group rule ID '{missing}' does not exist"),
        ));
    }
    let matching: Vec<Value> = all
        .into_iter()
        .filter(|r| ids.is_empty() || ids.iter().any(|id| r["securityGroupRuleId"] == *id))
        .filter(|r| filters::matches(r, &filters, &[]))
        .collect();
    let (page, next) = page(ctx, matching)?;
    Ok(json!({ "securityGroupRuleSet": page, "nextToken": next }))
}

/// Changes rules in place, keeping their IDs.
pub fn modify_rules(ctx: &Ctx) -> Result<Value, Fault> {
    let mut group = ctx.find(&SECURITY_GROUP, ctx.fields.required("GroupId")?)?;
    let id = group["groupId"].as_str().unwrap_or_default().to_owned();
    let mut all = rules(&group);
    for change in ctx.fields.list("SecurityGroupRule") {
        let rule_id = change.required("SecurityGroupRuleId")?;
        let Some(i) = all.iter().position(|r| r["securityGroupRuleId"] == rule_id) else {
            return Err(Fault::bad_request(
                "InvalidSecurityGroupRuleId.NotFound",
                format!("The security group rule ID '{rule_id}' does not exist"),
            ));
        };
        let request = change.sub("SecurityGroupRule");
        let (protocol, from, to) = ports(&request)?;
        let peer = match (
            request.get("CidrIpv4"),
            request.get("CidrIpv6"),
            request.get("ReferencedGroupId"),
            request.get("PrefixListId"),
        ) {
            (Some(c), ..) => {
                check_cidr(c)?;
                Peer::V4(c.to_owned())
            }
            (_, Some(c), ..) => Peer::V6(c.to_owned()),
            (_, _, Some(g), _) => Peer::Group(g.to_owned()),
            (_, _, _, Some(p)) => Peer::PrefixList(p.to_owned()),
            _ => {
                return Err(Fault::bad_request(
                    "MissingParameter",
                    "A rule needs a peer",
                ));
            }
        };
        let egress = all[i]["isEgress"].as_bool().unwrap_or(false);
        let mut changed = rule(
            egress,
            &protocol,
            from,
            to,
            peer,
            request.get("Description"),
            all[i]["tagSet"].clone(),
        );
        changed["securityGroupRuleId"] = json!(rule_id);
        all[i] = changed;
    }
    group["_rules"] = json!(all);
    ctx.put(&id, &group)?;
    Ok(done())
}

/// `UpdateSecurityGroupRuleDescriptionsIngress` (or `…Egress`): new
/// descriptions for rules named by ID or by their permissions.
pub fn describe_again(ctx: &Ctx, egress: bool) -> Result<Value, Fault> {
    let mut group = named(ctx)?;
    let id = group["groupId"].as_str().unwrap_or_default().to_owned();
    let mut all = rules(&group);
    let by_id = ctx.fields.list("SecurityGroupRuleDescription");
    if by_id.is_empty() {
        for asked in asked_rules(ctx, &id, egress)? {
            let Some(i) = all.iter().position(|r| same(r, &asked)) else {
                return Err(no_rule());
            };
            all[i]["description"] = asked["description"].clone();
        }
    } else {
        for change in by_id {
            let rule_id = change.required("SecurityGroupRuleId")?;
            let Some(rule) = all.iter_mut().find(|r| r["securityGroupRuleId"] == rule_id) else {
                return Err(no_rule());
            };
            rule["description"] = json!(change.get("Description").unwrap_or_default());
        }
    }
    group["_rules"] = json!(all);
    ctx.put(&id, &group)?;
    Ok(done())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gathers_rules_into_permissions() {
        let group = json!({
            "groupId": "sg-1",
            "_rules": [
                rule(false, "tcp", 22, 22, Peer::V4("10.0.0.0/8".into()), Some("ssh"), json!([])),
                rule(false, "tcp", 22, 22, Peer::Group("sg-2".into()), None, json!([])),
                rule(true, "-1", -1, -1, Peer::V4("0.0.0.0/0".into()), None, json!([])),
            ],
        });
        let shown = show(group);
        let ingress = shown["ipPermissions"].as_array().unwrap();
        assert_eq!(ingress.len(), 1);
        assert_eq!(ingress[0]["fromPort"], 22);
        assert_eq!(
            ingress[0]["ipRanges"],
            json!([{"cidrIp": "10.0.0.0/8", "description": "ssh"}])
        );
        assert_eq!(ingress[0]["groups"][0]["groupId"], "sg-2");
        let egress = &shown["ipPermissionsEgress"][0];
        assert_eq!(egress["ipProtocol"], "-1");
        assert!(egress.get("fromPort").is_none());
    }

    #[test]
    fn reads_protocols_and_ports() {
        let f = Fields::parse("IpProtocol=6&FromPort=80&ToPort=80");
        assert_eq!(ports(&f).unwrap(), ("tcp".into(), 80, 80));
        let f = Fields::parse("IpProtocol=tcp&FromPort=80");
        assert_eq!(ports(&f).unwrap_err().code, "InvalidParameterValue");
        let f = Fields::parse("IpProtocol=all");
        assert_eq!(ports(&f).unwrap(), ("-1".into(), -1, -1));
        let f = Fields::parse("IpProtocol=icmp&FromPort=8&ToPort=-1");
        assert_eq!(ports(&f).unwrap(), ("icmp".into(), 8, -1));
        assert!(ports(&Fields::parse("IpProtocol=bogus")).is_err());
    }
}
