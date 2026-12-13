//! Running containers: ferrocloud's access to a container engine, through
//! the Docker Engine API, so any Docker-compatible engine works (Docker,
//! Podman's Docker API, Ferrodock's). Services that run real things (RDS
//! today; Lambda, ECS and the others next) use it, never `docker`
//! commands.
//!
//! Everything ferrocloud starts carries the label `ferrocloud`, and
//! `ferrocloud.service` and `ferrocloud.resource`, so a reset and a
//! restart find it.
//!
//! - `http.rs`: HTTP to the engine over a Unix socket, a named pipe or
//!   TCP; its problems; reading what comes back.
//! - `containers.rs`: what a container is made from; create, start, stop,
//!   remove, look at, list, run commands in, put files in, logs, stats.
//! - `images.rs`: whether an image is here, and pulling it.
//! - `volumes.rs`: named volumes, where data outlives its container.
//! - `networks.rs`: the network ferrocloud's containers share, and
//!   networks of their own for some.
//! - `tar.rs`: the archive files are put into a container in.

mod containers;
mod http;
mod images;
mod networks;
mod tar;
mod volumes;

pub use containers::{Ran, Spec, State, Summary};
pub use http::{Address, Problem};

use hyper::Method;

/// The label on everything ferrocloud starts.
pub const LABEL: &str = "ferrocloud";
/// The label naming the service that started it: `rds`.
pub const SERVICE_LABEL: &str = "ferrocloud.service";
/// The label naming what it's for: an ARN.
pub const RESOURCE_LABEL: &str = "ferrocloud.resource";
/// The network ferrocloud's containers are on, reaching each other by
/// name.
pub const NETWORK: &str = "ferrocloud";

/// A container engine, at an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    address: Address,
}

impl Engine {
    pub fn at(address: Address) -> Self {
        Self { address }
    }

    /// The engine `DOCKER_HOST` names, else the usual places one listens.
    pub fn from_env() -> Self {
        if let Some(address) = std::env::var("DOCKER_HOST")
            .ok()
            .and_then(|host| parse_host(&host))
        {
            return Self::at(address);
        }
        Self::at(default_address())
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    /// Whether the engine answers.
    pub async fn ping(&self) -> Result<(), Problem> {
        self.call(Method::GET, "/_ping", http::Body::Empty)
            .await
            .map(drop)
    }

    /// The engine's version, as it says: `29.1.2`.
    pub async fn version(&self) -> Result<String, Problem> {
        let value = self
            .json(Method::GET, "/version", http::Body::Empty)
            .await?;
        Ok(value["Version"].as_str().unwrap_or_default().to_owned())
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: http::Body,
    ) -> Result<bytes::Bytes, Problem> {
        http::read(http::send(&self.address, method, path, body).await?).await
    }

    async fn json(
        &self,
        method: Method,
        path: &str,
        body: http::Body,
    ) -> Result<serde_json::Value, Problem> {
        http::json(http::send(&self.address, method, path, body).await?).await
    }
}

/// `DOCKER_HOST`'s value as an address: `unix:///…`, `npipe:////./pipe/…`
/// or `tcp://host:port`.
fn parse_host(host: &str) -> Option<Address> {
    if let Some(path) = host.strip_prefix("unix://") {
        #[cfg(unix)]
        return Some(Address::Unix(path.into()));
        #[cfg(not(unix))]
        return {
            let _ = path;
            None
        };
    }
    if let Some(name) = host.strip_prefix("npipe://") {
        #[cfg(windows)]
        return Some(Address::Pipe(name.replace('/', "\\")));
        #[cfg(not(windows))]
        return {
            let _ = name;
            None
        };
    }
    host.strip_prefix("tcp://")
        .map(|rest| Address::Tcp(rest.trim_end_matches('/').to_owned()))
}

/// Where engines usually listen on this kind of computer: the first
/// socket that's there.
#[cfg(unix)]
fn default_address() -> Address {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let mut places = vec![std::path::PathBuf::from("/var/run/docker.sock")];
    if let Some(home) = home {
        // Docker Desktop, Colima, Rancher Desktop and Podman on macOS.
        places.push(home.join(".docker/run/docker.sock"));
        places.push(home.join(".colima/default/docker.sock"));
        places.push(home.join(".rd/docker.sock"));
        places.push(home.join(".local/share/containers/podman/machine/podman.sock"));
    }
    // Rootless Docker and Podman on Linux.
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) {
        places.push(runtime.join("docker.sock"));
        places.push(runtime.join("podman/podman.sock"));
    }
    let first = places[0].clone();
    Address::Unix(places.into_iter().find(|p| p.exists()).unwrap_or(first))
}

#[cfg(windows)]
fn default_address() -> Address {
    Address::Pipe(r"\\.\pipe\docker_engine".to_owned())
}

/// A value made safe in a URL's query or path.
fn encode(text: &str) -> String {
    crate::query::percent_encode(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_docker_host() {
        assert_eq!(
            parse_host("tcp://127.0.0.1:2375/"),
            Some(Address::Tcp("127.0.0.1:2375".into()))
        );
        #[cfg(unix)]
        assert_eq!(
            parse_host("unix:///run/x.sock"),
            Some(Address::Unix("/run/x.sock".into()))
        );
        assert_eq!(parse_host("ssh://user@host"), None);
    }
}
