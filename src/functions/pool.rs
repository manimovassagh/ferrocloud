//! Environments: containers that run a function's code, kept warm and
//! used again; a new one (a cold start) when none is free; at most so
//! many at once; timed out, cleared when idle, and their output kept.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::{Notify, OnceCell, oneshot, watch};

use super::reach::{self, Reach};
use super::runtime::{Answer, Api, Job};
use super::zip::File;
use crate::engine::{Engine, NETWORK, Spec};

/// The label on an environment's container naming it.
pub const ENVIRONMENT_LABEL: &str = "ferrocloud.environment";
/// The label naming whose store it belongs to.
pub const OWNER_LABEL: &str = "ferrocloud.owner";

/// How long an idle environment is kept warm.
const KEEP_WARM: Duration = Duration::from_secs(10 * 60);
/// How long code may take to start before it's given up on.
const START_LIMIT: Duration = Duration::from_secs(120);
/// How long a request waits for a free environment, when it may wait.
const QUEUE_LIMIT: Duration = Duration::from_secs(60);
/// The most lines an environment holds before they're taken.
const MAX_LINES: usize = 10_000;

/// Files to put into the container: the folder, and what goes in it.
pub type Files = Vec<(String, Vec<File>)>;

/// What a function's environments are made from.
#[derive(Clone)]
pub struct Setup {
    /// The function: environments of one count together.
    pub group: String,
    /// This version of its code and settings: only an environment made
    /// from the same is used again.
    pub key: String,
    pub labels: Vec<(String, String)>,
    pub image: String,
    pub entrypoint: Option<Vec<String>>,
    pub command: Option<Vec<String>>,
    pub workdir: Option<String>,
    /// `NAME=value`, besides where its runtime API is.
    pub env: Vec<String>,
    pub memory_mb: u64,
    pub timeout: Duration,
    /// The most environments at once.
    pub concurrency: usize,
    /// Whether a request over that many fails at once (a reserved
    /// concurrency), rather than waiting for one to be free.
    pub throttle: bool,
    /// Its files, read only when a new environment is made.
    pub files: Arc<dyn Fn() -> Result<Files, String> + Send + Sync>,
}

/// One request.
pub struct Request {
    pub id: String,
    pub payload: Bytes,
    pub headers: Vec<(String, String)>,
}

/// How a request went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// What the code answered.
    Response(Bytes),
    /// The code failed, or couldn't start: the error's type and body.
    Error { kind: Option<String>, body: Bytes },
    /// It took longer than it may.
    TimedOut,
    /// The runtime stopped before answering.
    Exited,
    /// Too many at once.
    Throttled,
    /// It couldn't be run at all: why.
    Failed(String),
}

/// A request that ran, and what it printed.
#[derive(Debug, Clone)]
pub struct Ran {
    pub outcome: Outcome,
    /// The environment's ID, and when it was made (ms since 1970).
    pub environment: String,
    pub environment_created: u64,
    /// Whether the environment was made for it.
    pub cold: bool,
    /// How long making it took, ms.
    pub init_ms: f64,
    /// When the code took the request (ms since 1970), and how long it
    /// took to answer (ms).
    pub started: u64,
    pub duration_ms: f64,
    /// What it printed since the last request (lines started before
    /// `started` are its start-up's).
    pub lines: Vec<(u64, String)>,
    /// The most memory it's used, MiB.
    pub memory_used_mb: u64,
}

impl Ran {
    fn failed(outcome: Outcome) -> Self {
        Self {
            outcome,
            environment: String::new(),
            environment_created: 0,
            cold: false,
            init_ms: 0.0,
            started: crate::clock::now_millis(),
            duration_ms: 0.0,
            lines: Vec::new(),
            memory_used_mb: 0,
        }
    }
}

struct Environment {
    id: String,
    group: String,
    key: String,
    created: u64,
    api: Api,
    container: Mutex<Option<String>>,
    output: Mutex<Vec<(u64, String)>>,
    busy: AtomicBool,
    dead: watch::Sender<bool>,
    last_used: AtomicU64,
    memory_peak_mb: AtomicU64,
}

impl Environment {
    fn dead(&self) -> bool {
        *self.dead.borrow()
    }

    fn take_lines(&self) -> Vec<(u64, String)> {
        std::mem::take(&mut *self.output.lock().expect("not poisoned"))
    }
}

/// Every function's environments.
pub struct Pool {
    engine: Engine,
    environments: Mutex<Vec<Arc<Environment>>>,
    /// Environments being made, per function.
    starting: Mutex<HashMap<String, usize>>,
    /// The version each function is at now: older environments go.
    latest: Mutex<HashMap<String, String>>,
    freed: Notify,
    owner: OnceLock<String>,
    reach: OnceCell<Reach>,
}

impl Pool {
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            environments: Mutex::default(),
            starting: Mutex::default(),
            latest: Mutex::default(),
            freed: Notify::new(),
            owner: OnceLock::new(),
            reach: OnceCell::new(),
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Whose environments these are: the store's folder.
    pub fn set_owner(&self, owner: &str) {
        let _ = self.owner.set(owner.to_owned());
    }

    fn owner(&self) -> &str {
        self.owner.get().map_or("", String::as_str)
    }

    /// How containers reach ferrocloud, worked out once.
    pub async fn reach(&self) -> Reach {
        self.reach
            .get_or_init(|| reach::find(&self.engine))
            .await
            .clone()
    }

    /// Pulls the image unless it's here.
    pub async fn prepare(&self, image: &str) -> Result<(), String> {
        match self.engine.has_image(image).await {
            Ok(true) => Ok(()),
            Ok(false) => self
                .engine
                .pull(image, |_| {})
                .await
                .map_err(|e| format!("can't pull {image}: {e}")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Runs one request.
    pub async fn invoke(&self, setup: &Setup, request: Request) -> Ran {
        self.latest
            .lock()
            .expect("not poisoned")
            .insert(setup.group.clone(), setup.key.clone());
        let begun = std::time::Instant::now();
        let (environment, cold) = match self.acquire(setup).await {
            Ok(found) => found,
            Err(outcome) => return Ran::failed(outcome),
        };
        if cold && let Err(e) = self.boot(&environment, setup).await {
            self.discard(&environment).await;
            return Ran::failed(Outcome::Failed(e));
        }
        let (taken, taken_rx) = oneshot::channel();
        let (answer, answer_rx) = oneshot::channel();
        let deadline = crate::clock::now_millis() + setup.timeout.as_millis() as u64;
        let job = Job {
            id: request.id,
            payload: request.payload,
            deadline,
            headers: request.headers,
            taken,
            answer,
        };
        if environment.api.jobs.send(job).await.is_err() {
            self.discard(&environment).await;
            return Ran::failed(Outcome::Failed("the environment went away".into()));
        }
        let mut dead = environment.dead.subscribe();
        let start_limit = if cold {
            START_LIMIT
        } else {
            setup.timeout + START_LIMIT
        };
        let started = tokio::select! {
            taken = taken_rx => taken.ok(),
            _ = dead.wait_for(|d| *d) => None,
            () = tokio::time::sleep(start_limit) => None,
        };
        let init_ms = if cold {
            begun.elapsed().as_secs_f64() * 1000.0
        } else {
            0.0
        };
        let Some(started) = started else {
            // It never took the request: the code didn't start.
            let init_error = environment
                .api
                .init_error
                .lock()
                .expect("not poisoned")
                .take();
            let outcome = match init_error {
                Some(Answer::Error { kind, body }) => Outcome::Error { kind, body },
                _ if environment.dead() => Outcome::Exited,
                _ => Outcome::TimedOut,
            };
            tokio::time::sleep(Duration::from_millis(50)).await;
            let ran = self.finish(
                &environment,
                outcome,
                cold,
                init_ms,
                crate::clock::now_millis(),
                0.0,
            );
            self.discard(&environment).await;
            return ran;
        };
        let answered = tokio::select! {
            answer = answer_rx => answer.ok().map(Some),
            _ = dead.wait_for(|d| *d) => Some(None),
            () = tokio::time::sleep(setup.timeout) => None,
        };
        let duration_ms = crate::clock::now_millis().saturating_sub(started) as f64;
        let outcome = match answered {
            Some(Some(Answer::Response(body))) => Outcome::Response(body),
            Some(Some(Answer::Error { kind, body })) => Outcome::Error { kind, body },
            Some(None) => Outcome::Exited,
            None => Outcome::TimedOut,
        };
        // Lines printed just before the answer may still be on their way.
        tokio::time::sleep(Duration::from_millis(60)).await;
        let ran = self.finish(
            &environment,
            outcome.clone(),
            cold,
            init_ms,
            started,
            duration_ms,
        );
        if matches!(outcome, Outcome::TimedOut | Outcome::Exited) {
            self.discard(&environment).await;
        } else {
            self.release(&environment).await;
        }
        ran
    }

    fn finish(
        &self,
        environment: &Environment,
        outcome: Outcome,
        cold: bool,
        init_ms: f64,
        started: u64,
        duration_ms: f64,
    ) -> Ran {
        Ran {
            outcome,
            environment: environment.id.clone(),
            environment_created: environment.created,
            cold,
            init_ms,
            started,
            duration_ms,
            lines: environment.take_lines(),
            memory_used_mb: environment.memory_peak_mb.load(Ordering::Relaxed),
        }
    }

    /// A free environment for the setup, or room for a new one.
    async fn acquire(&self, setup: &Setup) -> Result<(Arc<Environment>, bool), Outcome> {
        let waited = tokio::time::Instant::now();
        loop {
            let notified = self.freed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let mut stale = Vec::new();
            let room = {
                let mut environments = self.environments.lock().expect("not poisoned");
                if let Some(free) = environments.iter().find(|e| {
                    e.key == setup.key
                        && !e.dead()
                        && e.busy
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                }) {
                    return Ok((free.clone(), false));
                }
                // Idle ones of an older version make room.
                environments.retain(|e| {
                    let old = e.group == setup.group
                        && e.key != setup.key
                        && !e.busy.load(Ordering::Acquire);
                    if old || e.dead() {
                        stale.push(e.clone());
                    }
                    !(old || e.dead())
                });
                let mut starting = self.starting.lock().expect("not poisoned");
                let running = environments
                    .iter()
                    .filter(|e| e.group == setup.group)
                    .count()
                    + starting.get(&setup.group).copied().unwrap_or(0);
                let room = running < setup.concurrency;
                if room {
                    *starting.entry(setup.group.clone()).or_default() += 1;
                }
                room
            };
            for environment in stale {
                self.remove_container(&environment).await;
            }
            if room {
                let made = self.make(setup).await;
                if let Some(count) = self
                    .starting
                    .lock()
                    .expect("not poisoned")
                    .get_mut(&setup.group)
                {
                    *count = count.saturating_sub(1);
                }
                return made.map(|e| (e, true)).map_err(Outcome::Failed);
            }
            if setup.throttle || waited.elapsed() > QUEUE_LIMIT {
                return Err(Outcome::Throttled);
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), notified).await;
        }
    }

    async fn make(&self, setup: &Setup) -> Result<Arc<Environment>, String> {
        let api = Api::start().await?;
        let id: String = crate::protocol::request_id().replace('-', "");
        let environment = Arc::new(Environment {
            id,
            group: setup.group.clone(),
            key: setup.key.clone(),
            created: crate::clock::now_millis(),
            api,
            container: Mutex::new(None),
            output: Mutex::default(),
            busy: AtomicBool::new(true),
            dead: watch::Sender::new(false),
            last_used: AtomicU64::new(crate::clock::now_millis()),
            memory_peak_mb: AtomicU64::new(0),
        });
        self.environments
            .lock()
            .expect("not poisoned")
            .push(environment.clone());
        Ok(environment)
    }

    /// Makes and starts the environment's container.
    async fn boot(&self, environment: &Arc<Environment>, setup: &Setup) -> Result<(), String> {
        let reach = self.reach().await;
        let files = (setup.files)()?;
        // `{environment}` and `{host}` in a value are this environment's ID
        // and where ferrocloud is, as the container sees it.
        let mut env: Vec<String> = setup
            .env
            .iter()
            .map(|v| {
                v.replace("{environment}", &environment.id)
                    .replace("{host}", &reach.host)
            })
            .collect();
        env.push(format!(
            "AWS_LAMBDA_RUNTIME_API={}:{}",
            reach.host, environment.api.port
        ));
        let mut labels = setup.labels.clone();
        labels.push((OWNER_LABEL.to_owned(), self.owner().to_owned()));
        labels.push((ENVIRONMENT_LABEL.to_owned(), environment.id.clone()));
        let spec = Spec {
            name: format!("ferrocloud-lambda-{}", &environment.id[..16]),
            image: setup.image.clone(),
            env,
            labels,
            command: setup.command.clone(),
            entrypoint: setup.entrypoint.clone(),
            workdir: setup.workdir.clone(),
            extra_hosts: reach.extra_hosts.clone(),
            network: Some((NETWORK.to_owned(), Vec::new())),
            memory_mb: Some(setup.memory_mb.max(128)),
            ..Spec::default()
        };
        let problem = |e: crate::engine::Problem| e.to_string();
        self.engine.ensure_network(NETWORK).await.map_err(problem)?;
        let id = self.engine.create(&spec).await.map_err(problem)?;
        *environment.container.lock().expect("not poisoned") = Some(id.clone());
        for (dir, files) in &files {
            let refs: Vec<(&str, &[u8], u32)> = files
                .iter()
                .map(|f| (f.name.as_str(), f.bytes.as_slice(), f.mode))
                .collect();
            self.engine
                .put_files_with_modes(&id, dir, &refs)
                .await
                .map_err(problem)?;
        }
        self.engine.start(&id).await.map_err(problem)?;
        // Its output, until it stops.
        let engine = self.engine.clone();
        let following = environment.clone();
        tokio::spawn(async move {
            let _ = engine
                .follow(&id, |at, line| {
                    let mut output = following.output.lock().expect("not poisoned");
                    if output.len() < MAX_LINES {
                        output.push((at, line));
                    }
                })
                .await;
            following.dead.send_replace(true);
        });
        Ok(())
    }

    /// Done with it for now: free for the next request, unless a newer
    /// version is there.
    async fn release(&self, environment: &Arc<Environment>) {
        let latest = self
            .latest
            .lock()
            .expect("not poisoned")
            .get(&environment.group)
            .cloned();
        if environment.dead() || latest.as_deref() != Some(environment.key.as_str()) {
            self.discard(environment).await;
            return;
        }
        environment
            .last_used
            .store(crate::clock::now_millis(), Ordering::Relaxed);
        environment.busy.store(false, Ordering::Release);
        self.freed.notify_waiters();
        self.sample_memory(environment);
    }

    /// Its memory now, for the next request's report.
    fn sample_memory(&self, environment: &Arc<Environment>) {
        let Some(id) = environment.container.lock().expect("not poisoned").clone() else {
            return;
        };
        let engine = self.engine.clone();
        let environment = environment.clone();
        tokio::spawn(async move {
            if let Ok(stats) = engine.stats(&id).await {
                let stats = &stats["memory_stats"];
                let bytes = stats["max_usage"]
                    .as_u64()
                    .or_else(|| stats["usage"].as_u64())
                    .unwrap_or(0);
                environment
                    .memory_peak_mb
                    .fetch_max(bytes.div_ceil(1024 * 1024), Ordering::Relaxed);
            }
        });
    }

    /// Takes it out of the pool and removes its container.
    async fn discard(&self, environment: &Arc<Environment>) {
        self.environments
            .lock()
            .expect("not poisoned")
            .retain(|e| !Arc::ptr_eq(e, environment));
        self.freed.notify_waiters();
        self.remove_container(environment).await;
    }

    async fn remove_container(&self, environment: &Environment) {
        environment.dead.send_replace(true);
        let id = environment.container.lock().expect("not poisoned").take();
        if let Some(id) = id {
            let _ = self.engine.remove(&id).await;
        }
    }

    /// Removes a function's environments: it changed, or it's gone.
    /// Busy ones go when they're done.
    /// `group` also covers groups named `<group>:…` (a function's versions).
    pub async fn forget(&self, group: &str) {
        let within = format!("{group}:");
        let mine = |g: &str| g == group || g.starts_with(&within);
        self.latest
            .lock()
            .expect("not poisoned")
            .retain(|g, _| !mine(g));
        let idle: Vec<Arc<Environment>> = {
            let mut environments = self.environments.lock().expect("not poisoned");
            let (idle, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut *environments)
                .into_iter()
                .partition(|e| mine(&e.group) && !e.busy.load(Ordering::Acquire));
            *environments = keep;
            idle
        };
        for environment in idle {
            self.remove_container(&environment).await;
        }
    }

    /// How many environments a function has, and how many are busy.
    /// `group` also covers groups named `<group>:…`.
    pub fn count(&self, group: &str) -> (usize, usize) {
        let within = format!("{group}:");
        let environments = self.environments.lock().expect("not poisoned");
        let mine = environments
            .iter()
            .filter(|e| e.group == group || e.group.starts_with(&within));
        let busy = mine
            .clone()
            .filter(|e| e.busy.load(Ordering::Acquire))
            .count();
        (mine.count(), busy)
    }

    /// Removes every environment: ferrocloud is stopping.
    pub async fn clear(&self) {
        let all = std::mem::take(&mut *self.environments.lock().expect("not poisoned"));
        for environment in all {
            self.remove_container(&environment).await;
        }
    }

    /// Clears idle environments and containers nothing knows of. `first`
    /// clears every container of this store's, as after a restart.
    pub async fn sweep(&self, first: bool) {
        let now = crate::clock::now_millis();
        let idle: Vec<Arc<Environment>> = {
            let mut environments = self.environments.lock().expect("not poisoned");
            let (idle, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut *environments)
                .into_iter()
                .partition(|e| {
                    e.dead()
                        || (!e.busy.load(Ordering::Acquire)
                            && now.saturating_sub(e.last_used.load(Ordering::Relaxed))
                                > KEEP_WARM.as_millis() as u64)
                });
            *environments = keep;
            idle
        };
        for environment in idle {
            self.remove_container(&environment).await;
        }
        let known: Vec<String> = self
            .environments
            .lock()
            .expect("not poisoned")
            .iter()
            .map(|e| e.id.clone())
            .collect();
        let owner = format!("{OWNER_LABEL}={}", self.owner());
        let Ok(containers) = self.engine.list(&owner).await else {
            return;
        };
        for container in containers {
            let Some(id) = container.label(ENVIRONMENT_LABEL) else {
                continue;
            };
            // One being made isn't known yet: only a restart clears those.
            if first || (!known.iter().any(|k| k == id) && container.status != "created") {
                let _ = self.engine.remove(&container.id).await;
            }
        }
    }
}
