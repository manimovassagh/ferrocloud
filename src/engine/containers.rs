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
    /// What runs the command, when not the image's own.
    pub entrypoint: Option<Vec<String>>,
    /// The folder it starts in, when not the image's own.
    pub workdir: Option<String>,
    /// More names it can look up: `host.docker.internal:host-gateway`.
    pub extra_hosts: Vec<String>,
    /// Ports it listens on, each published on the computer: on the given
    /// port, or on one the engine chooses.
    pub ports: Vec<(u16, Option<u16>)>,
    /// Named volumes and where they're mounted.
    pub volumes: Vec<(String, String)>,
    /// A shell command that succeeds once it's ready.
    pub health: Option<String>,
    /// The network it's on, and the names it's known by there.
    pub network: Option<(String, Vec<String>)>,
    /// Its address on that network, when it must be this one.
    pub ip: Option<String>,
    /// The name it calls itself.
    pub hostname: Option<String>,
    /// How many CPUs it may use, and how much memory, in MiB.
    pub cpus: Option<f64>,
    pub memory_mb: Option<u64>,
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
    /// Its address on each network it's on.
    pub addresses: Vec<(String, String)>,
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

/// A line the engine wrote with its time first,
/// `2026-12-13T18:33:37.123456789Z text`, as (ms since 1970, text).
fn stamped(line: &str) -> (u64, String) {
    let now = || crate::clock::now_millis();
    let Some((time, text)) = line.split_once(' ') else {
        return (now(), line.to_owned());
    };
    let whole = time.get(..19).map(|t| format!("{t}Z"));
    let Some(secs) = whole.as_deref().and_then(crate::clock::parse_date) else {
        return (now(), line.to_owned());
    };
    let fraction: String = time
        .get(20..)
        .unwrap_or_default()
        .chars()
        .take_while(char::is_ascii_digit)
        .chain(std::iter::repeat('0'))
        .take(3)
        .collect();
    (
        secs * 1000 + fraction.parse::<u64>().unwrap_or(0),
        text.trim_end_matches('\r').to_owned(),
    )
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
        if let Some(entrypoint) = &spec.entrypoint {
            body["Entrypoint"] = json!(entrypoint);
        }
        if let Some(workdir) = &spec.workdir {
            body["WorkingDir"] = json!(workdir);
        }
        if !spec.extra_hosts.is_empty() {
            body["HostConfig"]["ExtraHosts"] = json!(spec.extra_hosts);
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
            let mut endpoint = json!({ "Aliases": aliases });
            if let Some(ip) = &spec.ip {
                endpoint["IPAMConfig"] = json!({ "IPv4Address": ip });
            }
            body["NetworkingConfig"] = json!({ "EndpointsConfig": { network: endpoint } });
        }
        if let Some(hostname) = &spec.hostname {
            body["Hostname"] = json!(hostname);
        }
        if let Some(cpus) = spec.cpus {
            body["HostConfig"]["NanoCpus"] = json!((cpus * 1e9) as u64);
        }
        if let Some(mb) = spec.memory_mb {
            body["HostConfig"]["Memory"] = json!(mb * 1024 * 1024);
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
        let addresses = found["NetworkSettings"]["Networks"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, network)| {
                let ip = network["IPAddress"].as_str().filter(|ip| !ip.is_empty())?;
                Some((name.clone(), ip.to_owned()))
            })
            .collect();
        Ok(Some(State {
            id: found["Id"].as_str().unwrap_or_default().to_owned(),
            status: state["Status"].as_str().unwrap_or_default().to_owned(),
            health: state["Health"]["Status"].as_str().map(str::to_owned),
            exit_code: state["ExitCode"].as_i64().unwrap_or_default(),
            ports,
            started_at: state["StartedAt"].as_str().unwrap_or_default().to_owned(),
            addresses,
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

    /// The same with each file's mode (name, bytes, mode), and folders
    /// made as the names need them.
    pub async fn put_files_with_modes(
        &self,
        id: &str,
        dir: &str,
        files: &[(&str, &[u8], u32)],
    ) -> Result<(), Problem> {
        let path = format!("/containers/{}/archive?path={}", encode(id), encode(dir));
        self.call(
            Method::PUT,
            &path,
            Body::Tar(super::tar::archive_with_modes(files)),
        )
        .await
        .map(drop)
    }

    /// Calls `each` with every line it writes from now on, with the time
    /// (ms since 1970) it was written, until it stops.
    pub async fn follow(&self, id: &str, mut each: impl FnMut(u64, String)) -> Result<(), Problem> {
        use http_body_util::BodyExt;
        let path = format!(
            "/containers/{}/logs?stdout=true&stderr=true&timestamps=true&follow=true",
            encode(id)
        );
        let response = http::send(self.address(), Method::GET, &path, Body::Empty).await?;
        let mut body = response.into_body();
        let mut pending: Vec<u8> = Vec::new();
        let mut text: Vec<u8> = Vec::new();
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|e| Problem::Unreachable(e.to_string()))?;
            let Some(data) = frame.data_ref() else {
                continue;
            };
            pending.extend_from_slice(data);
            // Frames of an 8-byte header (stream, 0, 0, 0, length) and
            // the bytes, without a terminal.
            while pending.len() >= 8 {
                let length =
                    u32::from_be_bytes([pending[4], pending[5], pending[6], pending[7]]) as usize;
                if pending.len() < 8 + length {
                    break;
                }
                text.extend_from_slice(&pending[8..8 + length]);
                pending.drain(..8 + length);
            }
            while let Some(end) = text.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = text.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
                let (at, line) = stamped(&line);
                each(at, line);
            }
        }
        if !text.is_empty() {
            let (at, line) = stamped(&String::from_utf8_lossy(&text));
            each(at, line);
        }
        Ok(())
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

    /// Its output as it printed it, the last `lines` lines.
    pub async fn output(&self, id: &str, lines: u32) -> Result<String, Problem> {
        let path = format!(
            "/containers/{}/logs?stdout=true&stderr=true&tail={lines}",
            encode(id)
        );
        Ok(http::demux(
            &self.call(Method::GET, &path, Body::Empty).await?,
        ))
    }

    /// Changes how many CPUs and how much memory (MiB) it may use.
    pub async fn limit(&self, id: &str, cpus: f64, memory_mb: u64) -> Result<(), Problem> {
        let bytes = memory_mb * 1024 * 1024;
        let body =
            json!({ "NanoCpus": (cpus * 1e9) as u64, "Memory": bytes, "MemorySwap": bytes * 2 });
        self.call(
            Method::POST,
            &format!("/containers/{}/update", encode(id)),
            Body::Json(body),
        )
        .await
        .map(drop)
    }

    /// What it's using now, from [`Engine::stats`]: `cpu` (percent of one
    /// CPU), `memory` and `memory_limit` (bytes), and bytes in and out on
    /// the network and disk so far, with `…_rate`s (bytes a second) since
    /// `before`, an earlier measure. `at` is when, in milliseconds.
    pub async fn usage(&self, id: &str, before: &Value) -> Result<Value, Problem> {
        let stats = self.stats(id).await?;
        let cpu = {
            let total = |key: &str| {
                stats[key]["cpu_usage"]["total_usage"]
                    .as_f64()
                    .unwrap_or_default()
            };
            let system = |key: &str| stats[key]["system_cpu_usage"].as_f64().unwrap_or_default();
            let cpus = stats["cpu_stats"]["online_cpus"].as_f64().unwrap_or(1.0);
            let used = total("cpu_stats") - total("precpu_stats");
            let all = system("cpu_stats") - system("precpu_stats");
            if all > 0.0 {
                used / all * cpus * 100.0
            } else {
                0.0
            }
        };
        let memory = &stats["memory_stats"];
        let inactive = memory["stats"]["inactive_file"]
            .as_u64()
            .unwrap_or_default();
        let used = memory["usage"]
            .as_u64()
            .unwrap_or_default()
            .saturating_sub(inactive);
        let (mut rx, mut tx) = (0u64, 0u64);
        if let Some(networks) = stats["networks"].as_object() {
            for network in networks.values() {
                rx += network["rx_bytes"].as_u64().unwrap_or_default();
                tx += network["tx_bytes"].as_u64().unwrap_or_default();
            }
        }
        let (mut read, mut written) = (0u64, 0u64);
        for entry in stats["blkio_stats"]["io_service_bytes_recursive"]
            .as_array()
            .into_iter()
            .flatten()
        {
            match entry["op"].as_str().map(str::to_ascii_lowercase).as_deref() {
                Some("read") => read += entry["value"].as_u64().unwrap_or_default(),
                Some("write") => written += entry["value"].as_u64().unwrap_or_default(),
                _ => {}
            }
        }
        let mut out = json!({
            "at": crate::clock::now_millis(),
            "cpu": (cpu * 100.0).round() / 100.0,
            "memory": used,
            "memory_limit": memory["limit"].as_u64().unwrap_or_default(),
            "network_in": rx,
            "network_out": tx,
            "disk_read": read,
            "disk_written": written,
        });
        // Bytes a second since it was last measured.
        let seconds = out["at"]
            .as_u64()
            .unwrap_or_default()
            .saturating_sub(before["at"].as_u64().unwrap_or(u64::MAX)) as f64
            / 1000.0;
        for key in ["network_in", "network_out", "disk_read", "disk_written"] {
            let (Some(now), Some(before)) = (out[key].as_u64(), before[key].as_u64()) else {
                continue;
            };
            if seconds > 0.0 && now >= before {
                out[format!("{key}_rate")] = json!(((now - before) as f64 / seconds).round());
            }
        }
        Ok(out)
    }

    /// Its use of CPU, memory, network and disk now, as the engine gives it.
    pub async fn stats(&self, id: &str) -> Result<Value, Problem> {
        let path = format!("/containers/{}/stats?stream=false", encode(id));
        self.json(Method::GET, &path, Body::Empty).await
    }
}
