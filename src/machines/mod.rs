//! Machines, with no AWS in it, which EC2's instances are built on: each
//! one a container of a Linux image that stays up like a server, with
//! its own CPU and memory limits, a name and address on a network of its
//! own, the ports asked for published on the computer, and a script run
//! once at its first boot.
//!
//! - `boot.rs`: what a machine runs first: its user, its key, its script.
//!
//! Stopping, starting and removing one are the engine's own
//! ([`crate::engine::Engine`]); what's here is making one.

pub mod boot;

use crate::engine::{Engine, Problem, Spec, State};

/// What a machine is made from.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Its container's name.
    pub name: String,
    /// The image, with its registry: `mirror.gcr.io/library/ubuntu:24.04`.
    pub image: String,
    pub hostname: String,
    pub cpus: f64,
    pub memory_mb: u64,
    /// Its own network, and its address there (when it must be that one).
    pub network: String,
    pub ip: Option<String>,
    /// Another network it's on too, and its names there: the one
    /// ferrocloud's containers share.
    pub shared: Option<(String, Vec<String>)>,
    /// The user made at first boot, and the public key it may log in with.
    pub user: String,
    pub key: Option<String>,
    /// Run once at first boot when it starts with `#!`.
    pub script: Option<Vec<u8>>,
    /// Ports published on the computer, on ports the engine chooses.
    pub ports: Vec<u16>,
    pub labels: Vec<(String, String)>,
}

/// Makes a machine and starts it: pulls its image when it isn't here,
/// puts its boot files in, joins its networks. Gives back how it is.
pub async fn make(engine: &Engine, plan: &Plan) -> Result<State, Problem> {
    if !engine.has_image(&plan.image).await? {
        engine.pull(&plan.image, |_| {}).await?;
    }
    // One left from before (made halfway): gone.
    engine.remove(&plan.name).await?;
    let spec = Spec {
        name: plan.name.clone(),
        image: plan.image.clone(),
        labels: plan.labels.clone(),
        command: Some(vec!["/bin/sh".into(), format!("{}/boot", boot::DIR)]),
        ports: plan.ports.iter().map(|p| (*p, None)).collect(),
        network: Some((plan.network.clone(), vec![plan.hostname.clone()])),
        ip: plan.ip.clone(),
        hostname: Some(plan.hostname.clone()),
        cpus: Some(plan.cpus),
        memory_mb: Some(plan.memory_mb),
        ..Spec::default()
    };
    let id = engine.create(&spec).await?;
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("boot".into(), boot::SCRIPT.as_bytes().to_vec()),
        ("user".into(), format!("{}\n", plan.user).into_bytes()),
    ];
    if let Some(key) = &plan.key {
        files.push((
            "authorized_keys".into(),
            format!("{}\n", key.trim()).into_bytes(),
        ));
    }
    if let Some(script) = &plan.script {
        files.push(("user-data".into(), script.clone()));
    }
    let named: Vec<(String, &[u8])> = files
        .iter()
        .map(|(name, bytes)| {
            (
                format!("{}/{name}", boot::DIR.trim_start_matches('/')),
                bytes.as_slice(),
            )
        })
        .collect();
    let named: Vec<(&str, &[u8])> = named.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    engine.put_files(&id, "/", &named).await?;
    if let Some((network, aliases)) = &plan.shared {
        engine.ensure_network(network).await?;
        engine.connect(network, &id, aliases).await?;
    }
    engine.start(&id).await?;
    engine.inspect(&id).await?.ok_or_else(|| Problem::Api {
        status: 404,
        message: format!("{} went away as it started", plan.name),
    })
}
