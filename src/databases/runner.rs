//! The work that takes its time, done on its own: a loop that wakes when
//! asked and every few seconds, and starts a step for each database or
//! snapshot that's on its way somewhere (creating, stopping…), one at a
//! time each. Every half minute it also looks at the running ones and
//! clears away what's left of deleted ones (after a reset, say).

use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tokio::sync::Notify;

use super::records::{self, Database};
use super::{AVAILABLE, steps};
use crate::engine::{Engine, RESOURCE_LABEL, SERVICE_LABEL};
use crate::store::Store;

/// The label saying which ferrocloud (which data) a container is of.
pub const OWNER_LABEL: &str = "ferrocloud.owner";
/// The label naming the database or snapshot a container or volume is for.
pub const NAME_LABEL: &str = "ferrocloud.name";
/// The label saying what it is: `database` or `copy`.
pub const KIND_LABEL: &str = "ferrocloud.kind";

/// How often it looks round when nobody asks.
const ROUND: Duration = Duration::from_secs(5);
/// How often it looks at the running ones and clears away what's left.
const CHECK_MS: u64 = 30_000;
/// How often a running server is measured (and checked), in milliseconds.
const MEASURE_MS: u64 = 10_000;

pub struct Runner {
    pub engine: Engine,
    /// Where images come from: empty for Docker Hub.
    pub registry: String,
    /// The service its containers are labelled with: `rds`.
    pub service: &'static str,
    wake: Notify,
    check_now: AtomicBool,
    /// What's being worked on: `db:<id>`, `snapshot:<id>`.
    busy: Mutex<HashSet<String>>,
    owner: OnceLock<String>,
}

impl Runner {
    pub fn new(engine: Engine, registry: String, service: &'static str) -> Self {
        Self {
            engine,
            registry,
            service,
            wake: Notify::new(),
            check_now: AtomicBool::new(false),
            busy: Mutex::new(HashSet::new()),
            owner: OnceLock::new(),
        }
    }

    /// Looks round now: something was asked for.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Looks at everything now, clearing away what's left (after a reset).
    pub fn check_soon(&self) {
        self.check_now.store(true, Ordering::Relaxed);
        self.wake();
    }

    /// A database's container's name, and its volume's.
    pub fn container(id: &str) -> String {
        format!("ferrocloud-db-{id}")
    }

    pub fn snapshot_volume(id: &str) -> String {
        format!("ferrocloud-snapshot-{id}")
    }

    /// Which ferrocloud this is: the folder its data is in.
    pub fn owner(&self) -> &str {
        self.owner.get().map_or("", String::as_str)
    }

    /// The labels on everything made for `name`.
    pub fn labels(&self, kind: &str, name: &str, resource: &str) -> Vec<(String, String)> {
        vec![
            (SERVICE_LABEL.to_owned(), self.service.to_owned()),
            (RESOURCE_LABEL.to_owned(), resource.to_owned()),
            (OWNER_LABEL.to_owned(), self.owner().to_owned()),
            (NAME_LABEL.to_owned(), name.to_owned()),
            (KIND_LABEL.to_owned(), kind.to_owned()),
        ]
    }

    /// The loop, until ferrocloud stops.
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

    /// Starts a step for each that needs one and has none going.
    fn round(self: &Arc<Self>, store: &Arc<Store>, check: bool) {
        let now = crate::clock::now_millis();
        for db in records::databases(store).unwrap_or_default() {
            let measured = db.stats["at"].as_u64().unwrap_or_default();
            let due = check || now.saturating_sub(measured) >= MEASURE_MS;
            if steps::moving(&db.status) || (due && db.status == AVAILABLE) {
                let (runner, store) = (self.clone(), store.clone());
                self.spawn(format!("db:{}", db.id), async move {
                    steps::database(&runner, &store, &db.id).await;
                });
            }
        }
        for snapshot in records::snapshots(store).unwrap_or_default() {
            if snapshot.status == super::CREATING || snapshot.status == super::DELETING {
                let (runner, store) = (self.clone(), store.clone());
                self.spawn(format!("snapshot:{}", snapshot.id), async move {
                    steps::snapshot(&runner, &store, &snapshot.id).await;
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

    /// Removes this ferrocloud's containers and volumes whose database or
    /// snapshot is gone, and copies left by a stop halfway.
    async fn clear_away(&self, store: &Store) {
        let owner = format!("{OWNER_LABEL}={}", self.owner());
        let Ok(containers) = self.engine.list(&owner).await else {
            return;
        };
        let databases: HashSet<String> = records::databases(store)
            .unwrap_or_default()
            .into_iter()
            .map(|db: Database| db.id)
            .collect();
        let snapshots: HashSet<String> = records::snapshots(store)
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.id)
            .collect();
        for container in containers {
            let name = container.label(NAME_LABEL).unwrap_or_default();
            let stale = match container.label(KIND_LABEL) {
                Some("database") => !databases.contains(name),
                Some("copy") => container.status == "exited" || container.status == "created",
                _ => false,
            };
            if stale {
                let _ = self.engine.remove(&container.id).await;
            }
        }
        for volume in self.engine.volumes(&owner).await.unwrap_or_default() {
            let stale = if let Some(id) = volume.strip_prefix("ferrocloud-db-") {
                !databases.contains(id)
            } else if let Some(id) = volume.strip_prefix("ferrocloud-snapshot-") {
                !snapshots.contains(id)
            } else {
                false
            };
            if stale {
                let _ = self.engine.remove_volume(&volume).await;
            }
        }
    }
}
