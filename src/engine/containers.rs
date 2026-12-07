//! Containers: what one is made from, and everything done to one.

use hyper::Method;
use serde_json::{Value, json};

use super::http::{self, Body};
use super::{Engine, LABEL, Problem, encode};

/// What a container is made from.
#[derive(Debug, Clone, Default)]
pub struct Spec {
    /// Its name, unique on the engine.
    pub name: String,
    pub image: String,
    /// `NAME=value`.
    pub env: Vec<String>,
    /// Besides `ferrocloud`, which every one gets.
    pub labels: Vec<(String, String)>,
    /// The command, when not the image's own.
    pub command: Option<Vec<String>>,
    /// Ports it listens on, each published on the computer: on the given
    /// port, or on one the engine chooses.
    pub ports: Vec<(u16, Option<u16>)>,
    /// Named volumes and where they're mounted.
    pub volumes: Vec<(String, String)>,
    /// A shell command that succeeds once it's ready.
    pub health: Option<String>,
    /// The network it's on, and the names it's known by there.
    pub network: Option<(String, Vec<String>)>,
}

/// How a container is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub id: String,
    /// `created`, `running`, `paused`, `restarting`, `exited`, `dead`.
    pub status: String,
    /// `starting`, `healthy` or `unhealthy`, for one with a health check.
    pub health: Option<String>,
    pub exit_code: i64,
    /// Ports it listens on, and where each is published on the computer.
    pub ports: Vec<(u16, u16)>,
    /// When it last started, RFC 3339.
    pub started_at: String,
}

impl State {
    pub fn running(&self) -> bool {
        self.status == "running"
    }

    /// Running, and its health check (if it has one) passes.
    pub fn ready(&self) -> bool {
        self.running() && self.health.as_deref().is_none_or(|h| h == "healthy")
    }

    /// Where `port` is published on the computer.
    pub fn published(&self, port: u16) -> Option<u16> {
        self.ports
            .iter()
            .find(|(p, _)| *p == port)
            .map(|(_, host)| *host)
    }
}

/// How a command run in a container went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub code: i64,
    /// What it wrote to its standard output, and to its standard error.
    pub out: String,
    pub err: String,
}

/// One container, as a list gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub status: String,
    pub labels: Vec<(String, String)>,
}

impl Summary {
    pub fn label(&self, key: &str) -> Option<&str> {
        self.labels
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

impl Engine {
    /// Makes a container, not started yet; gives back its ID.
    pub async fn create(&self, spec: &Spec) -> Result<String, Problem> {
        let mut labels = serde_json::Map::new();
        labels.insert(LABEL.to_owned(), json!("1"));
        for (k, v) in &spec.labels {
            labels.insert(k.clone(), json!(v));
        }
        let exposed: serde_json::Map<String, Value> = spec
            .ports
            .iter()
            .map(|(p, _)| (format!("{p}/tcp"), json!({})))
            .collect();
        let bindings: serde_json::Map<String, Value> = spec
            .ports
            .iter()
            .map(|(p, host)| {
                let host = host.map(|h| h.to_string()).unwrap_or_default();
                (
                    format!("{p}/tcp"),
                    json!([{ "HostIp": "", "HostPort": host }]),
                )
            })
            .collect();
        let mounts: Vec<Value> = spec
            .volumes
            .iter()
            .map(|(name, target)| json!({ "Type": "volume", "Source": name, "Target": target }))
            .collect();
        let mut body = json!({
            "Image": spec.image,
            "Env": spec.env,
            "Labels": labels,
            "ExposedPorts": exposed,
            "HostConfig": { "PortBindings": bindings, "Mounts": mounts },
        });
        if let Some(command) = &spec.command {
            body["Cmd"] = json!(command);
        }
        if let Some(test) = &spec.health {
            // Every second at first, so it's ready as soon as it is.
            body["Healthcheck"] = json!({
                "Test": ["CMD-SHELL", test],
                "Interval": 5_000_000_000u64,
                "Timeout": 5_000_000_000u64,
                "Retries": 60,
                "StartPeriod": 300_000_000_000u64,
                "StartInterval": 1_000_000_000u64,
            });
        }
        if let Some((network, aliases)) = &spec.network {
            body["NetworkingConfig"] =
                json!({ "EndpointsConfig": { network: { "Aliases": aliases } } });
        }
        let path = format!("/containers/create?name={}", encode(&spec.name));
        let created = self.json(Method::POST, &path, Body::Json(body)).await?;
        Ok(created["Id"].as_str().unwrap_or_default().to_owned())
    }

    pub async fn start(&self, id: &str) -> Result<(), Problem> {
        match self
            .call(
                Method::POST,
                &format!("/containers/{}/start", encode(id)),
                Body::Empty,
            )
            .await
        {
            Err(e) if e.is_conflict() => Ok(()),
            other => other.map(drop),
        }
    }

    /// Stops it, asking first and forcing after `seconds`.
    pub async fn stop(&self, id: &str, seconds: u32) -> Result<(), Problem> {
        let path = format!("/containers/{}/stop?t={seconds}", encode(id));
        match self.call(Method::POST, &path, Body::Empty).await {
            Err(e) if e.is_conflict() => Ok(()),
            other => other.map(drop),
        }
    }

    pub async fn restart(&self, id: &str, seconds: u32) -> Result<(), Problem> {
        let path = format!("/containers/{}/restart?t={seconds}", encode(id));
        self.call(Method::POST, &path, Body::Empty).await.map(drop)
    }

    /// Removes it, running or not; gone already is fine.
    pub async fn remove(&self, id: &str) -> Result<(), Problem> {
        let path = format!("/containers/{}?force=true", encode(id));
        match self.call(Method::DELETE, &path, Body::Empty).await {
            Err(e) if e.is_not_found() => Ok(()),
            other => other.map(drop),
        }
    }

    pub async fn pause(&self, id: &str) -> Result<(), Problem> {
        self.call(
            Method::POST,
            &format!("/containers/{}/pause", encode(id)),
            Body::Empty,
        )
        .await
        .map(drop)
    }

    pub async fn unpause(&self, id: &str) -> Result<(), Problem> {
        self.call(
            Method::POST,
            &format!("/containers/{}/unpause", encode(id)),
            Body::Empty,
        )
        .await
        .map(drop)
    }

    /// Waits until it stops; gives back its exit code.
    pub async fn wait(&self, id: &str) -> Result<i64, Problem> {
        let done = self
            .json(
                Method::POST,
                &format!("/containers/{}/wait", encode(id)),
                Body::Empty,
            )
            .await?;
        Ok(done["StatusCode"].as_i64().unwrap_or(-1))
    }

    /// How it is now, by ID or name; None when there's none.
    pub async fn inspect(&self, id: &str) -> Result<Option<State>, Problem> {
        let found = match self
            .json(
                Method::GET,
                &format!("/containers/{}/json", encode(id)),
                Body::Empty,
            )
            .await
        {
            Err(e) if e.is_not_found() => return Ok(None),
            other => other?,
        };
        let state = &found["State"];
        let mut ports = Vec::new();
        if let Some(map) = found["NetworkSettings"]["Ports"].as_object() {
            for (key, bound) in map {
                let Some(port) = key.strip_suffix("/tcp").and_then(|p| p.parse::<u16>().ok())
                else {
                    continue;
                };
                let host = bound
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|b| b["HostPort"].as_str().and_then(|h| h.parse::<u16>().ok()));
                if let Some(host) = host {
                    ports.push((port, host));
                }
            }
        }
        ports.sort_unstable();
        Ok(Some(State {
            id: found["Id"].as_str().unwrap_or_default().to_owned(),
            status: state["Status"].as_str().unwrap_or_default().to_owned(),
            health: state["Health"]["Status"].as_str().map(str::to_owned),
            exit_code: state["ExitCode"].as_i64().unwrap_or_default(),
            ports,
            started_at: state["StartedAt"].as_str().unwrap_or_default().to_owned(),
        }))
    }

    /// The containers carrying `label` (`key` or `key=value`), running or not.
    pub async fn list(&self, label: &str) -> Result<Vec<Summary>, Problem> {
        let filters = json!({ "label": [label] }).to_string();
        let path = format!("/containers/json?all=true&filters={}", encode(&filters));
        let found = self.json(Method::GET, &path, Body::Empty).await?;
        Ok(found
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| Summary {
                id: c["Id"].as_str().unwrap_or_default().to_owned(),
                name: c["Names"][0]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches('/')
                    .to_owned(),
                status: c["State"].as_str().unwrap_or_default().to_owned(),
                labels: c["Labels"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
                    .collect(),
            })
            .collect())
    }

    /// Puts files (name, bytes) into folder `dir` of it, started or not.
    pub async fn put_files(
        &self,
        id: &str,
        dir: &str,
        files: &[(&str, &[u8])],
    ) -> Result<(), Problem> {
        let path = format!("/containers/{}/archive?path={}", encode(id), encode(dir));
        self.call(Method::PUT, &path, Body::Tar(super::tar::archive(files)))
            .await
            .map(drop)
    }

    /// Runs `command` in it, running; gives back how that went.
    pub async fn exec(&self, id: &str, command: &[&str]) -> Result<Ran, Problem> {
        let made = self
            .json(
                Method::POST,
                &format!("/containers/{}/exec", encode(id)),
                Body::Json(json!({ "Cmd": command, "AttachStdout": true, "AttachStderr": true })),
            )
            .await?;
        let exec = made["Id"].as_str().unwrap_or_default().to_owned();
        let output = self
            .call(
                Method::POST,
                &format!("/exec/{exec}/start"),
                Body::Json(json!({ "Detach": false, "Tty": false })),
            )
            .await?;
        let done = self
            .json(Method::GET, &format!("/exec/{exec}/json"), Body::Empty)
            .await?;
        let (out, err) = http::split(&output);
        Ok(Ran {
            code: done["ExitCode"].as_i64().unwrap_or(-1),
            out,
            err,
        })
    }

    /// Its last `lines` lines of output, with timestamps.
    pub async fn logs(&self, id: &str, lines: u32) -> Result<String, Problem> {
        let path = format!(
            "/containers/{}/logs?stdout=true&stderr=true&timestamps=true&tail={lines}",
            encode(id)
        );
        Ok(http::demux(
            &self.call(Method::GET, &path, Body::Empty).await?,
        ))
    }

    /// Its use of CPU, memory, network and disk now, as the engine gives it.
    pub async fn stats(&self, id: &str) -> Result<Value, Problem> {
        let path = format!("/containers/{}/stats?stream=false", encode(id));
        self.json(Method::GET, &path, Body::Empty).await
    }
}
