//! The work that takes its time, done on its own: a loop that wakes when
//! asked and every few seconds, and for each instance on its way
//! somewhere (pending, stopping, shutting down, rebooting) does it with
//! its container, then moves its record on. It also measures the running
//! ones, notices one whose container stopped by itself, forgets
//! terminated ones after an hour, and clears away containers and networks
//! whose instance or VPC is gone.

use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::Notify;

use super::instances::{self, PENDING, RUNNING, SHUTTING_DOWN, STOPPED, STOPPING, TERMINATED};
use super::{images, lock, records, types};
use crate::databases::runner::{KIND_LABEL, NAME_LABEL, OWNER_LABEL};
use crate::engine::{Engine, NETWORK, RESOURCE_LABEL, SERVICE_LABEL};
use crate::machines::{self, Plan};
use crate::store::Store;

/// How often it looks round when nobody asks.
const ROUND: Duration = Duration::from_secs(3);
/// How often it looks at the running ones and clears away what's left.
const CHECK_MS: u64 = 30_000;
/// How often a running instance is measured, in milliseconds.
const MEASURE_MS: u64 = 10_000;
/// How long a terminated instance stays listed, as in AWS.
const KEEP_TERMINATED_MS: u64 = 60 * 60 * 1000;

pub struct Runner {
    pub engine: Engine,
    /// Where images come from: empty for Docker Hub.
    pub registry: String,
    wake: Notify,
    check_now: AtomicBool,
    /// The instances being worked on.
    busy: Mutex<HashSet<String>>,
    owner: OnceLock<String>,
}

/// An instance's container's name.
pub fn container(id: &str) -> String {
    format!("ferrocloud-ec2-{id}")
}

/// A VPC's network's name.
pub fn network(vpc_id: &str) -> String {
    format!("ferrocloud-ec2-{vpc_id}")
}

impl Runner {
    pub fn new(engine: Engine, registry: String) -> Self {
        Self {
            engine,
            registry,
            wake: Notify::new(),
            check_now: AtomicBool::new(false),
            busy: Mutex::new(HashSet::new()),
            owner: OnceLock::new(),
        }
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Looks at everything now, clearing away what's left (after a reset).
    pub fn check_soon(&self) {
        self.check_now.store(true, Ordering::Relaxed);
        self.wake();
    }

    fn owner(&self) -> &str {
        self.owner.get().map_or("", String::as_str)
    }

    fn labels(&self, kind: &str, name: &str, resource: &str) -> Vec<(String, String)> {
        vec![
            (SERVICE_LABEL.to_owned(), "ec2".to_owned()),
            (RESOURCE_LABEL.to_owned(), resource.to_owned()),
            (OWNER_LABEL.to_owned(), self.owner().to_owned()),
            (NAME_LABEL.to_owned(), name.to_owned()),
            (KIND_LABEL.to_owned(), kind.to_owned()),
        ]
    }

    /// The image the engine runs, from the registry set.
    pub fn image(&self, image: &str) -> String {
        if self.registry.is_empty() {
            image.to_owned()
        } else {
            format!("{}/{image}", self.registry.trim_end_matches('/'))
        }
    }

    pub async fn run(self: Arc<Self>, store: Arc<Store>) {
        let _ = self.owner.set(store.files().display().to_string());
        let mut checked = 0;
        loop {
            let now = crate::clock::now_millis();
            let check = self.check_now.swap(false, Ordering::Relaxed)
                || now.saturating_sub(checked) >= CHECK_MS;
            if check {
                checked = now;
                self.clear_away(&store).await;
            }
            self.round(&store, check);
            tokio::select! {
                () = self.wake.notified() => {}
                () = tokio::time::sleep(ROUND) => {}
            }
        }
    }

    fn round(self: &Arc<Self>, store: &Arc<Store>, check: bool) {
        let now = crate::clock::now_millis();
        let all = records::everywhere(store, records::INSTANCE).unwrap_or_default();
        for (_, instance) in all {
            let id = instance["instanceId"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let state = instances::state_of(&instance).to_owned();
            if state == TERMINATED {
                let ended = instance["_ended"].as_u64().unwrap_or(now);
                if now.saturating_sub(ended) >= KEEP_TERMINATED_MS {
                    let _guard = lock();
                    let _ = records::remove(store, &id);
                }
                continue;
            }
            let measured = instance["_stats"]["at"].as_u64().unwrap_or_default();
            let due = check || now.saturating_sub(measured) >= MEASURE_MS;
            let moving = matches!(state.as_str(), PENDING | STOPPING | SHUTTING_DOWN)
                || instance["_reboot"] == true;
            if moving || (state == RUNNING && due) {
                let (runner, store) = (self.clone(), store.clone());
                self.spawn(id.clone(), async move {
                    runner.step(&store, &id).await;
                });
            }
        }
    }

    fn spawn(self: &Arc<Self>, key: String, work: impl Future<Output = ()> + Send + 'static) {
        let mut busy = self.busy.lock().unwrap_or_else(|p| p.into_inner());
        if !busy.insert(key.clone()) {
            return;
        }
        drop(busy);
        let runner = self.clone();
        tokio::spawn(async move {
            work.await;
            runner
                .busy
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&key);
            runner.wake();
        });
    }

    /// One step for one instance: whatever its state asks for.
    async fn step(&self, store: &Store, id: &str) {
        let Some((region, instance)) = find(store, id) else {
            return;
        };
        let name = container(id);
        match instances::state_of(&instance) {
            PENDING => match self.launch(store, &region, &instance).await {
                Ok(update) => {
                    edit(store, id, |i| {
                        if instances::state_of(i) != PENDING {
                            return false;
                        }
                        i["instanceState"] = instances::state(RUNNING);
                        merge(i, &update);
                        if let Some(ip) = update["privateIpAddress"].as_str() {
                            readdress(store, &region, i, ip);
                        }
                        true
                    });
                }
                Err(message) => {
                    let _ = self.engine.remove(&name).await;
                    end(
                        store,
                        id,
                        "Server.InternalError",
                        &format!("ferrocloud couldn't start it: {message}"),
                    );
                }
            },
            STOPPING => {
                if self.engine.stop(&name, 10).await.is_ok() {
                    edit(store, id, |i| {
                        if instances::state_of(i) != STOPPING {
                            return false;
                        }
                        i["instanceState"] = instances::state(STOPPED);
                        i["_ports"] = json!([]);
                        true
                    });
                }
            }
            SHUTTING_DOWN => {
                if self.engine.remove(&name).await.is_ok() {
                    end(store, id, "", "");
                }
            }
            RUNNING if instance["_reboot"] == true => {
                let _ = self.engine.restart(&name, 10).await;
                edit(store, id, |i| {
                    i["_reboot"] = json!(false);
                    true
                });
            }
            RUNNING => self.look_at(store, id, &instance).await,
            _ => {}
        }
    }

    /// Makes (or starts again) an instance's container. Gives back what
    /// its record learns: its address and ports.
    async fn launch(&self, store: &Store, region: &str, instance: &Value) -> Result<Value, String> {
        let id = instance["instanceId"].as_str().unwrap_or_default();
        let name = container(id);
        let vpc_id = instance["vpcId"].as_str().unwrap_or_default();
        let vpc = records::get(store, records::VPC, region, vpc_id)?
            .ok_or_else(|| format!("its VPC {vpc_id} is gone"))?;
        let vpc_cidr = vpc["cidrBlock"].as_str().unwrap_or_default();
        let net = network(vpc_id);
        let arn = format!("arn:aws:ec2:{region}:{}:instance/{id}", crate::ACCOUNT);
        // A network with no instances (one left by a ferrocloud gone) may
        // hold the range; it's made again when it's needed.
        let label = format!("{SERVICE_LABEL}=ec2");
        let _ = self.engine.free_range(&label, vpc_cidr, &net).await;
        let has_range = self
            .engine
            .ensure_network_with(&net, vpc_cidr, &self.labels("vpc", vpc_id, vpc_id))
            .await
            .map_err(|e| e.to_string())?;
        let kind = types::by_name(instance["instanceType"].as_str().unwrap_or_default())
            .ok_or("its instance type is unknown")?;
        let existing = self
            .engine
            .inspect(&name)
            .await
            .map_err(|e| e.to_string())?;
        let state = match existing {
            // Started again after a stop: its disk is as it was.
            Some(_) => {
                if instance["_resize"] == true {
                    self.engine
                        .limit(&name, f64::from(kind.vcpus), kind.memory_mb)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                self.engine.start(&name).await.map_err(|e| e.to_string())?;
                self.engine
                    .inspect(&name)
                    .await
                    .map_err(|e| e.to_string())?
                    .ok_or("its container went away")?
            }
            None => {
                let image = images::by_id(instance["imageId"].as_str().unwrap_or_default())
                    .ok_or("its image is unknown")?;
                let ip = instance["privateIpAddress"].as_str().unwrap_or_default();
                let script = instance["_attributes"]["userData"]
                    .as_str()
                    .filter(|d| !d.is_empty())
                    .and_then(crate::base64::decode);
                let plan = Plan {
                    name: name.clone(),
                    image: self.image(image.image),
                    hostname: instances::host_name(ip),
                    cpus: f64::from(kind.vcpus),
                    memory_mb: kind.memory_mb,
                    network: net.clone(),
                    ip: has_range.then(|| ip.to_owned()),
                    shared: Some((NETWORK.to_owned(), vec![id.to_owned()])),
                    user: instance["_user"].as_str().unwrap_or("ec2-user").to_owned(),
                    key: instance["_key"].as_str().map(str::to_owned),
                    script,
                    ports: published_ports(store, region, instance),
                    labels: self.labels("instance", id, &arn),
                };
                machines::make(&self.engine, &plan)
                    .await
                    .map_err(|e| e.to_string())?
            }
        };
        let mut update = json!({
            "_ports": state.ports.iter().map(|(port, host)| json!({"port": port, "hostPort": host})).collect::<Vec<_>>(),
            "_resize": false,
        });
        // Without its VPC's range, its address is the one the engine gave.
        if !has_range && let Some((_, ip)) = state.addresses.iter().find(|(n, _)| *n == net) {
            update["privateIpAddress"] = json!(ip);
        }
        Ok(update)
    }

    /// Measures a running instance, and notices one whose container
    /// stopped by itself (a `shutdown` inside it) or was removed.
    async fn look_at(&self, store: &Store, id: &str, instance: &Value) {
        let name = container(id);
        match self.engine.inspect(&name).await {
            Ok(None) => end(
                store,
                id,
                "Server.InternalError",
                "Its container was removed outside ferrocloud.",
            ),
            Ok(Some(state)) if !state.running() => {
                let behaviour = instance["_attributes"]["instanceInitiatedShutdownBehavior"]
                    .as_str()
                    .unwrap_or("stop");
                let to = if behaviour == "terminate" {
                    SHUTTING_DOWN
                } else {
                    STOPPED
                };
                edit(store, id, |i| {
                    if instances::state_of(i) != RUNNING {
                        return false;
                    }
                    i["instanceState"] = instances::state(to);
                    i["stateReason"] = json!({
                        "code": "Client.InstanceInitiatedShutdown",
                        "message": "Client.InstanceInitiatedShutdown: Instance initiated shutdown",
                    });
                    true
                });
            }
            Ok(Some(_)) => {
                if let Ok(stats) = self.engine.usage(&name, &instance["_stats"]).await {
                    edit(store, id, |i| {
                        i["_stats"] = stats.clone();
                        true
                    });
                }
            }
            Err(_) => {}
        }
    }

    /// Removes this ferrocloud's EC2 containers whose instance is gone or
    /// terminated, and networks whose VPC is gone.
    async fn clear_away(&self, store: &Store) {
        let owner = format!("{OWNER_LABEL}={}", self.owner());
        let live: HashSet<String> = records::everywhere(store, records::INSTANCE)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, i)| instances::state_of(i) != TERMINATED)
            .filter_map(|(_, i)| i["instanceId"].as_str().map(str::to_owned))
            .collect();
        if let Ok(containers) = self.engine.list(&owner).await {
            for c in containers {
                if c.label(SERVICE_LABEL) == Some("ec2")
                    && c.label(KIND_LABEL) == Some("instance")
                    && !live.contains(c.label(NAME_LABEL).unwrap_or_default())
                {
                    let _ = self.engine.remove(&c.id).await;
                }
            }
        }
        let vpcs: HashSet<String> = records::everywhere(store, records::VPC)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, v)| v["vpcId"].as_str().map(str::to_owned))
            .collect();
        for name in self.engine.networks(&owner).await.unwrap_or_default() {
            if let Some(vpc) = name.strip_prefix("ferrocloud-ec2-")
                && !vpcs.contains(vpc)
            {
                let _ = self.engine.remove_network(&name).await;
            }
        }
    }
}

/// The TCP ports an instance's security groups let in from addresses, to
/// publish on the computer: each port of a rule's range, for ranges of
/// up to 20 ports.
fn published_ports(store: &Store, region: &str, instance: &Value) -> Vec<u16> {
    let mut ports = Vec::new();
    for group in instance["groupSet"].as_array().into_iter().flatten() {
        let id = group["groupId"].as_str().unwrap_or_default();
        let Ok(Some(found)) = records::get(store, records::SECURITY_GROUP, region, id) else {
            continue;
        };
        for rule in found["_rules"].as_array().into_iter().flatten() {
            let from_addresses = rule["cidrIpv4"].is_string() || rule["cidrIpv6"].is_string();
            if rule["isEgress"] == true || rule["ipProtocol"] != "tcp" || !from_addresses {
                continue;
            }
            let (from, to) = (
                rule["fromPort"].as_i64().unwrap_or(0),
                rule["toPort"].as_i64().unwrap_or(0),
            );
            if from < 1 || to < from || to - from >= 20 {
                continue;
            }
            for port in from..=to {
                let port = port as u16;
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    ports.sort_unstable();
    ports
}

/// An instance by its ID, in whichever region, with that region.
fn find(store: &Store, id: &str) -> Option<(String, Value)> {
    records::everywhere(store, records::INSTANCE)
        .ok()?
        .into_iter()
        .find(|(_, i)| i["instanceId"] == id)
}

/// Changes an instance's record, one change at a time with the requests;
/// `change` says whether it changed anything.
fn edit(store: &Store, id: &str, change: impl FnOnce(&mut Value) -> bool) {
    let _guard = lock();
    let Some((_, mut instance)) = find(store, id) else {
        return;
    };
    if change(&mut instance) {
        let _ = records::put(store, id, &instance);
    }
}

/// Gives an instance the address the engine chose, when its network
/// couldn't have its VPC's range: in its record, its DNS name and its
/// network interface.
fn readdress(store: &Store, region: &str, instance: &mut Value, ip: &str) {
    let dns = instances::dns_name(region, ip);
    instance["privateDnsName"] = json!(dns);
    if let Some(eni) = instance["networkInterfaceSet"].get_mut(0) {
        eni["privateIpAddress"] = json!(ip);
        eni["privateDnsName"] = json!(dns);
        for address in eni["privateIpAddressesSet"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            address["privateIpAddress"] = json!(ip);
            address["privateDnsName"] = json!(dns);
        }
        let eni_id = eni["networkInterfaceId"].as_str().unwrap_or_default();
        if let Ok(Some(mut record)) =
            records::get(store, records::NETWORK_INTERFACE, region, eni_id)
        {
            record["privateIpAddress"] = json!(ip);
            record["privateDnsName"] = json!(dns);
            record["privateIpAddressesSet"] = eni["privateIpAddressesSet"].clone();
            let _ = records::put(store, eni_id, &record);
        }
    }
}

/// Copies `update`'s fields into `into`.
fn merge(into: &mut Value, update: &Value) {
    if let Some(fields) = update.as_object() {
        for (k, v) in fields {
            into[k] = v.clone();
        }
    }
}

/// Terminates an instance's record: its network interface and root
/// volume go, as they're deleted on termination; `code` and `message`
/// say why, when it wasn't asked for.
fn end(store: &Store, id: &str, code: &str, message: &str) {
    let mut gone = Vec::new();
    edit(store, id, |i| {
        if instances::state_of(i) == TERMINATED {
            return false;
        }
        i["instanceState"] = instances::state(TERMINATED);
        i["_ended"] = json!(crate::clock::now_millis());
        i["_ports"] = json!([]);
        if !code.is_empty() {
            i["stateReason"] = json!({"code": code, "message": message});
            i["_note"] = json!(message);
        }
        for eni in i["networkInterfaceSet"].as_array().into_iter().flatten() {
            gone.extend(eni["networkInterfaceId"].as_str().map(str::to_owned));
        }
        for device in i["blockDeviceMapping"].as_array().into_iter().flatten() {
            gone.extend(device["ebs"]["volumeId"].as_str().map(str::to_owned));
        }
        i["networkInterfaceSet"] = json!([]);
        i["blockDeviceMapping"] = json!([]);
        i["privateDnsName"] = json!("");
        true
    });
    let _guard = lock();
    for id in gone {
        let _ = records::remove(store, &id);
    }
}
