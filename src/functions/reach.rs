//! How a function's container reaches ferrocloud: for its runtime API,
//! and for the AWS APIs its code calls.
//!
//! - In a container itself, ferrocloud joins the network its containers
//!   share, as `ferrocloud`, and they call it by that name.
//! - On the computer, containers call it at `host.docker.internal`, which
//!   the engine points at the computer.
//! - `FERROCLOUD_HOST_FOR_CONTAINERS` names another host, for setups
//!   where neither works.

use crate::engine::{Engine, NETWORK};

/// How containers reach ferrocloud.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    /// The host name they call.
    pub host: String,
    /// More `name:address` entries their containers need.
    pub extra_hosts: Vec<String>,
}

/// Works out how containers reach this ferrocloud.
pub async fn find(engine: &Engine) -> Reach {
    if let Ok(host) = std::env::var("FERROCLOUD_HOST_FOR_CONTAINERS")
        && !host.trim().is_empty()
    {
        return Reach {
            host: host.trim().to_owned(),
            extra_hosts: Vec::new(),
        };
    }
    if let Some(own) = own_container(engine).await {
        let _ = engine.ensure_network(NETWORK).await;
        if engine
            .connect(NETWORK, &own, &["ferrocloud".to_owned()])
            .await
            .is_ok()
        {
            return Reach {
                host: "ferrocloud".into(),
                extra_hosts: Vec::new(),
            };
        }
    }
    Reach {
        host: "host.docker.internal".into(),
        extra_hosts: vec!["host.docker.internal:host-gateway".into()],
    }
}

/// This program's own container, when it runs in one the engine knows.
async fn own_container(engine: &Engine) -> Option<String> {
    let in_one = std::path::Path::new("/.dockerenv").exists()
        || std::path::Path::new("/run/.containerenv").exists();
    if !in_one {
        return None;
    }
    let name = std::fs::read_to_string("/etc/hostname").ok()?;
    let name = name.trim();
    engine
        .inspect(name)
        .await
        .ok()
        .flatten()
        .map(|state| state.id)
}
