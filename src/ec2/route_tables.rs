//! Route tables: each VPC's main one and the ones made for subnets, their
//! routes, and which subnets they're associated with.

use serde_json::{Value, json};

use super::cidr::Cidr;
use super::{
    Ctx, INTERNET_GATEWAY, ROUTE_TABLE, SUBNET, VPC, describe as describe_kind, done, in_use,
    invalid, records,
};
use crate::ACCOUNT;
use crate::protocol::Fault;

/// Where a route can go: the request's field, and the route's.
const TARGETS: &[(&str, &str)] = &[
    ("GatewayId", "gatewayId"),
    ("VpcEndpointId", "gatewayId"),
    ("NatGatewayId", "natGatewayId"),
    ("NetworkInterfaceId", "networkInterfaceId"),
    ("InstanceId", "instanceId"),
    ("VpcPeeringConnectionId", "vpcPeeringConnectionId"),
    ("TransitGatewayId", "transitGatewayId"),
    ("EgressOnlyInternetGatewayId", "egressOnlyInternetGatewayId"),
    ("LocalGatewayId", "localGatewayId"),
    ("CarrierGatewayId", "carrierGatewayId"),
    ("CoreNetworkArn", "coreNetworkArn"),
];

/// What a route's for.
const DESTINATIONS: &[(&str, &str)] = &[
    ("DestinationCidrBlock", "destinationCidrBlock"),
    ("DestinationIpv6CidrBlock", "destinationIpv6CidrBlock"),
    ("DestinationPrefixListId", "destinationPrefixListId"),
];

/// Keeps a new route table with the route within its VPC; the main one
/// is associated with the VPC itself.
pub fn make(ctx: &Ctx, vpc_id: &str, main: bool, tags: Value) -> Result<Value, Fault> {
    let vpc = ctx.find(&VPC, vpc_id)?;
    let id = records::new_id("rtb");
    let associations = if main {
        json!([{
            "routeTableAssociationId": records::new_id("rtbassoc"),
            "routeTableId": id,
            "main": true,
            "associationState": {"state": "associated"},
        }])
    } else {
        json!([])
    };
    let table = json!({
        "routeTableId": id,
        "vpcId": vpc_id,
        "ownerId": ACCOUNT,
        "routeSet": [{
            "destinationCidrBlock": vpc["cidrBlock"],
            "gatewayId": "local",
            "state": "active",
            "origin": "CreateRouteTable",
        }],
        "associationSet": associations,
        "propagatingVgwSet": [],
        "tagSet": tags,
    });
    ctx.add(&ROUTE_TABLE, &id, &table)?;
    Ok(table)
}

pub fn is_main(table: &Value) -> bool {
    associations(table).iter().any(|a| a["main"] == true)
}

fn associations(table: &Value) -> Vec<Value> {
    table["associationSet"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// A VPC's main route table.
pub fn main_of(ctx: &Ctx, vpc_id: &str) -> Result<Value, Fault> {
    ctx.all(&ROUTE_TABLE)?
        .into_iter()
        .find(|t| t["vpcId"] == vpc_id && is_main(t))
        .ok_or_else(|| Fault::internal(format!("{vpc_id} has no main route table")))
}

pub fn add_route(ctx: &Ctx, id: &str, route: Value) -> Result<(), Fault> {
    let mut table = ctx.find(&ROUTE_TABLE, id)?;
    if let Some(routes) = table["routeSet"].as_array_mut() {
        routes.push(route);
    }
    ctx.put(id, &table)
}

/// Takes a deleted subnet out of every route table's associations.
pub fn forget_subnet(ctx: &Ctx, subnet_id: &str) -> Result<(), Fault> {
    for mut table in ctx.all(&ROUTE_TABLE)? {
        let Some(list) = table["associationSet"].as_array_mut() else {
            continue;
        };
        let before = list.len();
        list.retain(|a| a["subnetId"] != subnet_id);
        if list.len() != before {
            let id = table["routeTableId"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            ctx.put(&id, &table)?;
        }
    }
    Ok(())
}

pub fn create(ctx: &Ctx) -> Result<Value, Fault> {
    let vpc_id = ctx.fields.required("VpcId")?;
    let table = make(ctx, vpc_id, false, ctx.new_tags(&ROUTE_TABLE))?;
    Ok(json!({ "routeTable": table }))
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    describe_kind(ctx, &ROUTE_TABLE, "RouteTableId", &[], |t| t)
}

pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("RouteTableId")?;
    let table = ctx.find(&ROUTE_TABLE, id)?;
    if !associations(&table).is_empty() {
        return Err(in_use(format!(
            "The routeTable '{id}' has dependencies and cannot be deleted."
        )));
    }
    ctx.remove(id)?;
    Ok(done())
}

/// `CreateRoute`, or `ReplaceRoute` when `replace`.
pub fn create_route(ctx: &Ctx, replace: bool) -> Result<Value, Fault> {
    let id = ctx.fields.required("RouteTableId")?;
    let mut table = ctx.find(&ROUTE_TABLE, id)?;
    let (dest_field, dest) = destination(ctx)?;
    let targets: Vec<(&str, &str)> = TARGETS
        .iter()
        .filter_map(|(param, field)| Some((*field, ctx.fields.get(param)?)))
        .collect();
    let [(target_field, target)] = targets[..] else {
        return Err(invalid(
            "The request must contain exactly one of gatewayId, natGatewayId, networkInterfaceId, \
             instanceId, vpcPeeringConnectionId, transitGatewayId, egressOnlyInternetGatewayId, \
             localGatewayId, carrierGatewayId or vpcEndpointId",
        ));
    };
    if target.starts_with("igw-") {
        ctx.find(&INTERNET_GATEWAY, target)?;
    }
    let routes = table["routeSet"].as_array_mut().expect("a list of routes");
    let existing = routes.iter().position(|r| r[dest_field] == dest);
    let route = json!({
        dest_field: dest,
        target_field: target,
        "state": "active",
        "origin": "CreateRoute",
    });
    match (existing, replace) {
        (Some(i), _) if routes[i]["gatewayId"] == "local" => {
            return Err(invalid(format!(
                "cannot replace or create the local route {dest}"
            )));
        }
        (Some(_), false) => {
            return Err(Fault::bad_request(
                "RouteAlreadyExists",
                format!("The route identified by {dest} already exists."),
            ));
        }
        (Some(i), true) => routes[i] = route,
        (None, false) => routes.push(route),
        (None, true) => return Err(no_route(id, dest)),
    }
    ctx.put(id, &table)?;
    Ok(done())
}

fn destination<'a>(ctx: &'a Ctx) -> Result<(&'static str, &'a str), Fault> {
    let found: Vec<(&str, &str)> = DESTINATIONS
        .iter()
        .filter_map(|(param, field)| Some((*field, ctx.fields.get(param)?)))
        .collect();
    let [(field, value)] = found[..] else {
        return Err(Fault::bad_request(
            "MissingParameter",
            "The request must contain the parameter destinationCidrBlock or destinationIpv6CidrBlock",
        ));
    };
    if field == "destinationCidrBlock" && Cidr::parse(value).is_none() {
        return Err(invalid(format!(
            "Value ({value}) for parameter destinationCidrBlock is invalid. This is not a valid CIDR block."
        )));
    }
    Ok((field, value))
}

fn no_route(id: &str, dest: &str) -> Fault {
    Fault::bad_request(
        "InvalidRoute.NotFound",
        format!("no route with destination-cidr-block {dest} in route table {id}"),
    )
}

pub fn delete_route(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("RouteTableId")?;
    let mut table = ctx.find(&ROUTE_TABLE, id)?;
    let (field, dest) = destination(ctx)?;
    let routes = table["routeSet"].as_array_mut().expect("a list of routes");
    let Some(i) = routes.iter().position(|r| r[field] == dest) else {
        return Err(no_route(id, dest));
    };
    if routes[i]["gatewayId"] == "local" {
        return Err(invalid(format!(
            "cannot remove local route {dest} in route table {id}"
        )));
    }
    routes.remove(i);
    ctx.put(id, &table)?;
    Ok(done())
}

pub fn associate(ctx: &Ctx) -> Result<Value, Fault> {
    let id = ctx.fields.required("RouteTableId")?;
    let mut table = ctx.find(&ROUTE_TABLE, id)?;
    let (field, target) = match (ctx.fields.get("SubnetId"), ctx.fields.get("GatewayId")) {
        (Some(subnet), _) => {
            let found = ctx.find(&SUBNET, subnet)?;
            if found["vpcId"] != table["vpcId"] {
                return Err(invalid(format!(
                    "Route table {id} and subnet {subnet} belong to different networks"
                )));
            }
            ("subnetId", subnet)
        }
        (None, Some(gateway)) => {
            ctx.find(&INTERNET_GATEWAY, gateway)?;
            ("gatewayId", gateway)
        }
        (None, None) => {
            return Err(Fault::bad_request(
                "MissingParameter",
                "The request must contain the parameter subnetId or gatewayId",
            ));
        }
    };
    let taken = ctx
        .all(&ROUTE_TABLE)?
        .iter()
        .flat_map(associations)
        .any(|a| a[field] == target);
    if taken {
        return Err(Fault::bad_request(
            "Resource.AlreadyAssociated",
            format!(
                "the specified association for route table {id} conflicts with an existing association"
            ),
        ));
    }
    let association_id = records::new_id("rtbassoc");
    if let Some(list) = table["associationSet"].as_array_mut() {
        list.push(json!({
            "routeTableAssociationId": association_id,
            "routeTableId": id,
            field: target,
            "main": false,
            "associationState": {"state": "associated"},
        }));
    }
    ctx.put(id, &table)?;
    Ok(json!({
        "associationId": association_id,
        "associationState": {"state": "associated"},
    }))
}

/// The route table holding an association, and where in its list.
fn find_association(ctx: &Ctx, association_id: &str) -> Result<(Value, usize), Fault> {
    ctx.all(&ROUTE_TABLE)?
        .into_iter()
        .find_map(|table| {
            let i = associations(&table)
                .iter()
                .position(|a| a["routeTableAssociationId"] == association_id)?;
            Some((table, i))
        })
        .ok_or_else(|| {
            Fault::bad_request(
                "InvalidAssociationID.NotFound",
                format!("The association ID '{association_id}' does not exist"),
            )
        })
}

pub fn disassociate(ctx: &Ctx) -> Result<Value, Fault> {
    let association_id = ctx.fields.required("AssociationId")?;
    let (mut table, i) = find_association(ctx, association_id)?;
    if table["associationSet"][i]["main"] == true {
        return Err(invalid(format!(
            "cannot disassociate the main route table association {association_id}"
        )));
    }
    let id = table["routeTableId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if let Some(list) = table["associationSet"].as_array_mut() {
        list.remove(i);
    }
    ctx.put(&id, &table)?;
    Ok(done())
}

/// Moves an association (a subnet's, or a VPC's main one) to another
/// route table of the same VPC.
pub fn replace_association(ctx: &Ctx) -> Result<Value, Fault> {
    let association_id = ctx.fields.required("AssociationId")?;
    let new_id = ctx.fields.required("RouteTableId")?;
    let mut target = ctx.find(&ROUTE_TABLE, new_id)?;
    let (mut table, i) = find_association(ctx, association_id)?;
    if table["vpcId"] != target["vpcId"] {
        return Err(invalid(format!(
            "Route table {new_id} belongs to a different network"
        )));
    }
    let old_id = table["routeTableId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let mut association = table["associationSet"][i].clone();
    let fresh = records::new_id("rtbassoc");
    association["routeTableAssociationId"] = json!(fresh);
    association["routeTableId"] = json!(new_id);
    if old_id == new_id {
        table["associationSet"][i] = association;
        ctx.put(new_id, &table)?;
    } else {
        if let Some(list) = table["associationSet"].as_array_mut() {
            list.remove(i);
        }
        ctx.put(&old_id, &table)?;
        if let Some(list) = target["associationSet"].as_array_mut() {
            list.push(association);
        }
        ctx.put(new_id, &target)?;
    }
    Ok(json!({
        "newAssociationId": fresh,
        "associationState": {"state": "associated"},
    }))
}
