//! Each step a database or snapshot takes on its way somewhere: making
//! its server (image, volume, container, first start), starting,
//! stopping, rebooting, changing, deleting, and copying its data. A step
//! moves a record on only from the status it started from, so a change
//! asked for meanwhile (a delete while it's being made) wins.

use std::time::Duration;

use serde_json::{Value, json};

use super::engines::{Kind, Release};
use super::records::{self, Database, Snapshot};
use super::runner::Runner;
use super::{
    AVAILABLE, BACKING_UP, CREATING, DELETING, FAILED, MODIFYING, REBOOTING, STARTING, STOPPED,
    STOPPING,
};
use crate::engine::{NETWORK, Spec};
use crate::store::Store;

/// The longest a server is waited for, the first time (an image's
/// set-up included) or after a start.
const READY_WITHIN: Duration = Duration::from_secs(600);

/// Whether a database in this status has a step to take.
pub fn moving(status: &str) -> bool {
    [CREATING, STARTING, STOPPING, REBOOTING, MODIFYING, DELETING].contains(&status)
}

/// Takes the step a database's status calls for.
pub async fn database(runner: &Runner, store: &Store, id: &str) {
    let Ok(Some(db)) = records::database(store, id) else {
        return;
    };
    let status = db.status.clone();
    let done = match status.as_str() {
        CREATING => create(runner, store, &db).await.map(|()| AVAILABLE),
        STARTING => start(runner, store, &db).await.map(|()| AVAILABLE),
        STOPPING => runner
            .engine
            .stop(&Runner::container(id), 30)
            .await
            .or_else(|e| {
                if e.is_not_found() {
                    Ok(())
                } else {
                    Err(e.to_string())
                }
            })
            .map(|()| STOPPED),
        REBOOTING => reboot(runner, store, &db).await.map(|()| AVAILABLE),
        MODIFYING => modify(runner, store, &db).await.map(|()| AVAILABLE),
        DELETING => {
            if let Err(e) = delete(runner, store, &db).await {
                note(store, id, &format!("Couldn't delete it yet: {e}"));
            }
            return;
        }
        AVAILABLE => {
            check(runner, store, &db).await;
            return;
        }
        _ => return,
    };
    match done {
        Ok(next) => {
            let _ = records::move_database(store, id, &[&status], next, "");
        }
        // One that never started can't be used; one that did is tried again.
        Err(e) if status == CREATING => {
            let _ = records::move_database(store, id, &[CREATING], FAILED, &e);
        }
        Err(e) => note(store, id, &e),
    }
}

fn note(store: &Store, id: &str, text: &str) {
    let _ = records::change_database(store, id, |db| {
        let changed = db.note != text;
        db.note = text.to_owned();
        changed
    });
}

fn kind_of(db: &Database) -> Result<(Kind, Release), String> {
    let kind = Kind::of(&db.engine).ok_or_else(|| format!("no engine {}", db.engine))?;
    Ok((kind, kind.release_of(&db.version)))
}

/// The image, pulled if it isn't here, saying how far the download is.
async fn image(
    runner: &Runner,
    store: &Store,
    id: &str,
    kind: Kind,
    release: Release,
) -> Result<String, String> {
    let image = kind.image(release, &runner.registry);
    if runner
        .engine
        .has_image(&image)
        .await
        .map_err(|e| e.to_string())?
    {
        return Ok(image);
    }
    note(store, id, &format!("Downloading the image {image}"));
    let mut said = 0;
    runner
        .engine
        .pull(&image, |part| {
            if part >= said + 5 {
                said = part;
                note(
                    store,
                    id,
                    &format!("Downloading the image {image} ({part}%)"),
                );
            }
        })
        .await
        .map_err(|e| format!("couldn't download the image {image}: {e}"))?;
    Ok(image)
}

/// Makes a database's server for the first time: from empty, or from a
/// snapshot's data.
async fn create(runner: &Runner, store: &Store, db: &Database) -> Result<(), String> {
    let (kind, release) = kind_of(db)?;
    let image = image(runner, store, &db.id, kind, release).await?;
    let engine = &runner.engine;
    engine
        .ensure_network(NETWORK)
        .await
        .map_err(|e| e.to_string())?;
    let volume = Runner::container(&db.id);
    engine
        .create_volume(&volume, &runner.labels("database", &db.id, &db.resource))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(snapshot) = &db.from_snapshot {
        note(store, &db.id, "Copying the snapshot's data");
        copy(runner, &image, &Runner::snapshot_volume(snapshot), &volume).await?;
    }
    note(store, &db.id, &format!("Starting {}", kind.title()));
    make_container(runner, store, db, &image, db.from_snapshot.is_none()).await?;
    note(
        store,
        &db.id,
        &format!("Waiting for {} to take connections", kind.title()),
    );
    ready(runner, store, db, CREATING).await?;
    // Only a major version asked for: the one it runs.
    if db.details["exact_version"].as_bool() != Some(true) {
        let command = kind.server_version(db);
        let command: Vec<&str> = command.iter().map(String::as_str).collect();
        if let Ok(ran) = runner
            .engine
            .exec(&Runner::container(&db.id), &command)
            .await
            && ran.code == 0
            && let Some(version) = super::engines::plain_version(&ran.out)
        {
            let _ = records::change_database(store, &db.id, |d| {
                d.version = version;
                true
            });
        }
    }
    Ok(())
}

/// Makes its container and starts it: on the port asked for, else the one
/// it had, else one the engine chooses.
async fn make_container(
    runner: &Runner,
    store: &Store,
    db: &Database,
    image: &str,
    fresh: bool,
) -> Result<(), String> {
    let (kind, release) = kind_of(db)?;
    let name = Runner::container(&db.id);
    let mut spec = Spec {
        name: name.clone(),
        image: image.to_owned(),
        env: kind.env(db),
        labels: runner.labels("database", &db.id, &db.resource),
        command: None,
        ports: vec![(kind.port(), db.port.or(db.host_port))],
        volumes: vec![(name.clone(), kind.data_dir(release).to_owned())],
        health: Some(kind.health().to_owned()),
        network: Some((NETWORK.to_owned(), vec![db.id.clone()])),
    };
    let engine = &runner.engine;
    // A container of that name left from before (a stop halfway): gone.
    engine.remove(&name).await.map_err(|e| e.to_string())?;
    let mut id = engine.create(&spec).await.map_err(|e| e.to_string())?;
    let files = kind.init_files(db);
    if fresh && !files.is_empty() {
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, t)| (n.as_str(), t.as_bytes()))
            .collect();
        engine
            .put_files(&id, "/docker-entrypoint-initdb.d", &files)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Err(e) = engine.start(&id).await {
        let taken = e.to_string().contains("already allocated")
            || e.to_string().contains("address already in use");
        if !taken || spec.ports[0].1.is_none() {
            return Err(e.to_string());
        }
        // The port is taken: on any.
        engine.remove(&id).await.map_err(|e| e.to_string())?;
        spec.ports[0].1 = None;
        id = engine.create(&spec).await.map_err(|e| e.to_string())?;
        if fresh && !files.is_empty() {
            let files: Vec<(&str, &[u8])> = files
                .iter()
                .map(|(n, t)| (n.as_str(), t.as_bytes()))
                .collect();
            engine
                .put_files(&id, "/docker-entrypoint-initdb.d", &files)
                .await
                .map_err(|e| e.to_string())?;
        }
        engine.start(&id).await.map_err(|e| e.to_string())?;
    }
    let state = engine.inspect(&id).await.map_err(|e| e.to_string())?;
    let port = state.and_then(|s| s.published(kind.port()));
    records::change_database(store, &db.id, |db| {
        db.host_port = port;
        true
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok(())
}

/// Waits until it takes connections, while it's still `status`.
async fn ready(runner: &Runner, store: &Store, db: &Database, status: &str) -> Result<(), String> {
    let name = Runner::container(&db.id);
    let started = tokio::time::Instant::now();
    loop {
        match records::database(store, &db.id) {
            Ok(Some(now)) if now.status == status => {}
            // Something else was asked for meanwhile.
            _ => return Ok(()),
        }
        let state = runner
            .engine
            .inspect(&name)
            .await
            .map_err(|e| e.to_string())?;
        let Some(state) = state else {
            return Err("its container is gone".to_owned());
        };
        if state.ready() {
            return Ok(());
        }
        if state.status == "exited" || state.status == "dead" {
            let logs = runner.engine.logs(&name, 8).await.unwrap_or_default();
            return Err(format!(
                "it stopped (exit code {}): {}",
                state.exit_code,
                last_lines(&logs)
            ));
        }
        if started.elapsed() > READY_WITHIN {
            return Err("it didn't take connections within 10 minutes".to_owned());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// The end of a log, without timestamps, on one line.
fn last_lines(logs: &str) -> String {
    logs.lines()
        .map(|line| line.split_once(' ').map_or(line, |(_, rest)| rest).trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Starts it, or starts it again: a new container from its data, so its
/// health is checked afresh and it's on the port it had (one the engine
/// chose could change on a restart).
async fn renew(runner: &Runner, store: &Store, db: &Database, status: &str) -> Result<(), String> {
    let name = Runner::container(&db.id);
    runner.engine.stop(&name, 30).await.or_else(|e| {
        if e.is_not_found() {
            Ok(())
        } else {
            Err(e.to_string())
        }
    })?;
    let (kind, release) = kind_of(db)?;
    let image = image(runner, store, &db.id, kind, release).await?;
    runner
        .engine
        .ensure_network(NETWORK)
        .await
        .map_err(|e| e.to_string())?;
    let db = records::database(store, &db.id)
        .map_err(|e| format!("{e:?}"))?
        .unwrap_or_else(|| db.clone());
    make_container(runner, store, &db, &image, false).await?;
    ready(runner, store, &db, status).await
}

async fn start(runner: &Runner, store: &Store, db: &Database) -> Result<(), String> {
    renew(runner, store, db, STARTING).await
}

async fn reboot(runner: &Runner, store: &Store, db: &Database) -> Result<(), String> {
    renew(runner, store, db, REBOOTING).await
}

/// Makes the changes still to make: a new container (a new port), a new
/// password.
async fn modify(runner: &Runner, store: &Store, db: &Database) -> Result<(), String> {
    let name = Runner::container(&db.id);
    if db.pending["recreate"].as_bool() == Some(true) {
        runner
            .engine
            .remove(&name)
            .await
            .map_err(|e| e.to_string())?;
        records::change_database(store, &db.id, |d| {
            d.pending["recreate"] = Value::Null;
            true
        })
        .map_err(|e| format!("{e:?}"))?;
    }
    if runner
        .engine
        .inspect(&name)
        .await
        .map_err(|e| e.to_string())?
        .is_none()
    {
        let (kind, release) = kind_of(db)?;
        let image = image(runner, store, &db.id, kind, release).await?;
        let db = records::database(store, &db.id)
            .map_err(|e| format!("{e:?}"))?
            .unwrap_or_else(|| db.clone());
        make_container(runner, store, &db, &image, false).await?;
    } else {
        runner
            .engine
            .start(&name)
            .await
            .map_err(|e| e.to_string())?;
    }
    ready(runner, store, db, MODIFYING).await?;
    if let Some(password) = db.pending["password"].as_str() {
        let (kind, _) = kind_of(db)?;
        let command = kind.set_password(db, password);
        let command: Vec<&str> = command.iter().map(String::as_str).collect();
        let ran = runner
            .engine
            .exec(&name, &command)
            .await
            .map_err(|e| e.to_string())?;
        if ran.code != 0 {
            return Err(format!("couldn't change the password: {}", ran.err.trim()));
        }
        let password = password.to_owned();
        records::change_database(store, &db.id, |d| {
            d.password = password;
            d.pending["password"] = Value::Null;
            true
        })
        .map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

/// Deletes it: a last snapshot first when one was asked for, then its
/// container and its data.
async fn delete(runner: &Runner, store: &Store, db: &Database) -> Result<(), String> {
    let name = Runner::container(&db.id);
    if let Some(snapshot) = db.pending["final_snapshot"].as_str()
        && let Ok(Some(snap)) = records::snapshot(store, snapshot)
        && snap.status == CREATING
    {
        take(runner, store, &snap, db).await?;
    }
    runner
        .engine
        .remove(&name)
        .await
        .map_err(|e| e.to_string())?;
    runner
        .engine
        .remove_volume(&name)
        .await
        .map_err(|e| e.to_string())?;
    records::remove_database(store, &db.id).map_err(|e| format!("{e:?}"))?;
    Ok(())
}

/// Looks at one that should be running: started again, from its data,
/// when its container stopped or went; and measured.
async fn check(runner: &Runner, store: &Store, db: &Database) {
    let name = Runner::container(&db.id);
    let state = match runner.engine.inspect(&name).await {
        Ok(state) => state,
        // No engine now: nothing to say about it.
        Err(_) => return,
    };
    match state {
        None => {
            let _ = records::move_database(
                store,
                &db.id,
                &[AVAILABLE],
                STARTING,
                "Its container was gone: starting a new one from its data",
            );
        }
        Some(state) if !state.running() => {
            let _ = records::move_database(
                store,
                &db.id,
                &[AVAILABLE],
                STARTING,
                "Its container had stopped: starting it again",
            );
        }
        Some(state) => {
            if state.published(kind_of(db).map(|(k, _)| k.port()).unwrap_or_default())
                != db.host_port
            {
                let port = state.published(kind_of(db).map(|(k, _)| k.port()).unwrap_or_default());
                let _ = records::change_database(store, &db.id, |d| {
                    d.host_port = port;
                    true
                });
            }
            let mut stats = measure(runner, db).await;
            // When its container started, for "running for 2 hours".
            stats["started"] = json!(state.started_at);
            let _ = records::change_database(store, &db.id, |d| {
                d.stats = stats;
                true
            });
        }
    }
}

/// Its use of CPU, memory, network and disk, and its connections.
async fn measure(runner: &Runner, db: &Database) -> Value {
    let name = Runner::container(&db.id);
    let Ok(stats) = runner.engine.stats(&name).await else {
        return Value::Null;
    };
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
        .saturating_sub(db.stats["at"].as_u64().unwrap_or(u64::MAX)) as f64
        / 1000.0;
    for key in ["network_in", "network_out", "disk_read", "disk_written"] {
        let (Some(now), Some(before)) = (out[key].as_u64(), db.stats[key].as_u64()) else {
            continue;
        };
        if seconds > 0.0 && now >= before {
            out[format!("{key}_rate")] = json!(((now - before) as f64 / seconds).round());
        }
    }
    if let Ok((kind, _)) = kind_of(db) {
        for (key, command) in [
            ("connections", kind.connections(db)),
            ("size", kind.size(db)),
        ] {
            let command: Vec<&str> = command.iter().map(String::as_str).collect();
            if let Ok(ran) = runner.engine.exec(&name, &command).await
                && ran.code == 0
                && let Ok(n) = ran.out.trim().parse::<u64>()
            {
                out[key] = json!(n);
            }
        }
    }
    out
}

/// Takes the step a snapshot's status calls for.
pub async fn snapshot(runner: &Runner, store: &Store, id: &str) {
    let Ok(Some(snap)) = records::snapshot(store, id) else {
        return;
    };
    if snap.status == DELETING {
        if runner
            .engine
            .remove_volume(&Runner::snapshot_volume(id))
            .await
            .is_ok()
        {
            let _ = records::remove_snapshot(store, id);
        }
        return;
    }
    let Ok(Some(db)) = records::database(store, &snap.database) else {
        // Its database went before it was taken.
        let _ = records::change_snapshot(store, id, |s| {
            s.status = FAILED.to_owned();
            s.details["failure"] = json!("its database was deleted first");
            true
        });
        return;
    };
    if db.status == DELETING {
        return;
    }
    let result = take(runner, store, &snap, &db).await;
    let _ = records::move_database(store, &db.id, &[BACKING_UP], AVAILABLE, "");
    if let Err(e) = result {
        let _ = records::change_snapshot(store, id, |s| {
            s.status = FAILED.to_owned();
            s.details["failure"] = json!(e);
            true
        });
    }
}

/// Copies a database's data into a snapshot: paused for the copy if it's
/// running, so the copy is of one moment.
async fn take(
    runner: &Runner,
    store: &Store,
    snap: &Snapshot,
    db: &Database,
) -> Result<(), String> {
    let (kind, release) = kind_of(db)?;
    let image = image(runner, store, &db.id, kind, release).await?;
    let volume = Runner::snapshot_volume(&snap.id);
    runner
        .engine
        .create_volume(
            &volume,
            &runner.labels("snapshot", &snap.id, &snap.resource),
        )
        .await
        .map_err(|e| e.to_string())?;
    // The container and its volume have the same name.
    let container = Runner::container(&db.id);
    let running = matches!(runner.engine.inspect(&container).await, Ok(Some(s)) if s.running());
    if running {
        runner
            .engine
            .pause(&container)
            .await
            .map_err(|e| e.to_string())?;
    }
    let copied = copy(runner, &image, &container, &volume).await;
    if running {
        let _ = runner.engine.unpause(&container).await;
    }
    copied?;
    records::change_snapshot(store, &snap.id, |s| {
        s.status = AVAILABLE.to_owned();
        s.progress = 100;
        true
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok(())
}

/// Copies everything in one volume into another, with a container of
/// `image` that does only that.
async fn copy(runner: &Runner, image: &str, from: &str, to: &str) -> Result<(), String> {
    let spec = Spec {
        name: format!(
            "ferrocloud-copy-{}",
            crate::sts::random("", 10).to_ascii_lowercase()
        ),
        image: image.to_owned(),
        labels: runner.labels("copy", to, ""),
        command: Some(vec!["sh".into(), "-c".into(), "cp -a /from/. /to/".into()]),
        volumes: vec![
            (from.to_owned(), "/from".to_owned()),
            (to.to_owned(), "/to".to_owned()),
        ],
        ..Spec::default()
    };
    let engine = &runner.engine;
    let id = engine.create(&spec).await.map_err(|e| e.to_string())?;
    let result = async {
        engine.start(&id).await?;
        let code = engine.wait(&id).await?;
        let logs = engine.logs(&id, 5).await.unwrap_or_default();
        Ok::<_, crate::engine::Problem>((code, logs))
    }
    .await;
    let _ = engine.remove(&id).await;
    match result {
        Ok((0, _)) => Ok(()),
        Ok((code, logs)) => Err(format!(
            "the copy failed (exit code {code}): {}",
            last_lines(&logs)
        )),
        Err(e) => Err(e.to_string()),
    }
}
