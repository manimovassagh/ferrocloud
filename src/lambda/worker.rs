//! What runs in the background: getting functions ready (their images
//! pulled) so they turn `Active`, running events with their retries and
//! destinations, and clearing idle environments.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use super::invoke::{self, Later};
use super::{Ctx, code, records};
use crate::clock;
use crate::functions::pool::{Outcome, Pool};
use crate::json_input::Input;
use crate::queues;
use crate::store::Store;

/// How often idle environments are looked for.
const SWEEP: Duration = Duration::from_secs(30);
/// How long a retry waits, per try (AWS waits minutes; here it's quick).
const RETRY_DELAY: Duration = Duration::from_secs(1);

pub async fn run(
    pool: Arc<Pool>,
    wake: Arc<Notify>,
    later: mpsc::UnboundedSender<Later>,
    mut inbox: mpsc::UnboundedReceiver<Later>,
    store: Arc<Store>,
) {
    pool.set_owner(&store.files().display().to_string());
    if pool.engine().ping().await.is_ok() {
        pool.sweep(true).await;
    }
    let preparing: Arc<Mutex<HashSet<String>>> = Arc::default();
    let mut sweep = tokio::time::interval(SWEEP);
    loop {
        tokio::select! {
            job = inbox.recv() => {
                let Some(job) = job else { return };
                tokio::spawn(event(pool.clone(), store.clone(), later.clone(), job));
            }
            () = wake.notified() => ready(&pool, &store, &preparing),
            _ = sweep.tick() => {
                ready(&pool, &store, &preparing);
                pool.sweep(false).await;
            }
        }
    }
}

/// Starts getting every function that's waiting ready.
fn ready(pool: &Arc<Pool>, store: &Arc<Store>, preparing: &Arc<Mutex<HashSet<String>>>) {
    let waiting = {
        let db = store.db();
        records::everywhere(&db, records::FUNCTION).unwrap_or_default()
    };
    for (region, name, config) in waiting {
        let busy = config["State"] == "Pending" || config["LastUpdateStatus"] == "InProgress";
        if !busy {
            continue;
        }
        let key = format!(
            "{region}:{name}:{}",
            config["RevisionId"].as_str().unwrap_or_default()
        );
        if !preparing.lock().expect("not poisoned").insert(key.clone()) {
            continue;
        }
        let image = config["_image"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| code::image(config["Runtime"].as_str().unwrap_or_default()));
        let (pool, store, preparing) = (pool.clone(), store.clone(), preparing.clone());
        tokio::spawn(async move {
            let result = match image {
                Some(image) => pool.prepare(&image).await,
                None => Err("ferrocloud has no image for this runtime".to_owned()),
            };
            settle(&store, &region, &name, result);
            preparing.lock().expect("not poisoned").remove(&key);
        });
    }
}

/// Marks a function ready (and publishes it when asked), or failed.
fn settle(store: &Store, region: &str, name: &str, result: Result<(), String>) {
    let db = store.db();
    let Ok(tx) = db.unchecked_transaction() else {
        return;
    };
    let Ok(Some(mut config)) = records::get(&tx, region, records::FUNCTION, name) else {
        return;
    };
    let map = config.as_object_mut().expect("an object");
    for field in [
        "StateReason",
        "StateReasonCode",
        "LastUpdateStatusReason",
        "LastUpdateStatusReasonCode",
    ] {
        map.remove(field);
    }
    let publish = map.remove("_publish").is_some();
    match &result {
        Ok(()) => {
            config["State"] = json!("Active");
            config["LastUpdateStatus"] = json!("Successful");
        }
        Err(why) => {
            config["State"] = json!("Failed");
            config["StateReason"] = json!(why);
            config["StateReasonCode"] = json!("ImageAccessDenied");
            config["LastUpdateStatus"] = json!("Failed");
            config["LastUpdateStatusReason"] = json!(why);
            config["LastUpdateStatusReasonCode"] = json!("ImageAccessDenied");
        }
    }
    if records::put(&tx, region, records::FUNCTION, name, &config).is_err() {
        return;
    }
    if publish && result.is_ok() {
        let ctx = Ctx {
            db: &tx,
            store,
            region: region.to_owned(),
            now: clock::now_millis(),
            input: Input::empty(),
            query: &[],
            names: Vec::new(),
            host: String::new(),
            changed: Default::default(),
        };
        let _ = super::functions::publish_version(&ctx, name, None);
    }
    let _ = tx.commit();
}

/// Runs an event, retrying it or sending it on as its settings say.
async fn event(
    pool: Arc<Pool>,
    store: Arc<Store>,
    later: mpsc::UnboundedSender<Later>,
    job: Later,
) {
    let Ok(target) = invoke::target(&store, &job.region, &job.name, job.qualifier.as_deref())
    else {
        return;
    };
    let settings = target.latest["_eventConfig"]
        .get(job.qualifier.as_deref().unwrap_or("$LATEST"))
        .cloned()
        .unwrap_or(Value::Null);
    let retries = settings["MaximumRetryAttempts"].as_u64().unwrap_or(2) as u32;
    let max_age = settings["MaximumEventAgeInSeconds"]
        .as_u64()
        .unwrap_or(21_600)
        * 1000;
    let too_old = clock::now_millis().saturating_sub(job.sent) > max_age;
    if target.config["State"] == "Pending" && !too_old {
        // Not ready yet: it runs once it is.
        tokio::time::sleep(RETRY_DELAY).await;
        let _ = later.send(job);
        return;
    }
    let (ran, _) = invoke::run(
        &pool,
        &store,
        &target,
        job.payload.clone(),
        &job.request_id,
        None,
    )
    .await;
    let again = match &ran.outcome {
        Outcome::Response(_) => false,
        Outcome::Throttled => !too_old,
        _ => job.attempt < retries && !too_old,
    };
    if again {
        tokio::time::sleep(RETRY_DELAY * (job.attempt + 1)).await;
        let attempt = if ran.outcome == Outcome::Throttled {
            job.attempt
        } else {
            job.attempt + 1
        };
        let _ = later.send(Later { attempt, ..job });
        return;
    }
    let finished = invoke::destination_record(&job, &target, &ran, job.attempt);
    let side = if finished.success {
        "OnSuccess"
    } else {
        "OnFailure"
    };
    let destination = settings["DestinationConfig"][side]["Destination"].as_str();
    if let Some(arn) = destination {
        send(
            &store,
            &later,
            arn,
            finished.record.to_string(),
            &job.region,
        );
    } else if !finished.success
        && let Some(arn) = target.config["DeadLetterConfig"]["TargetArn"].as_str()
    {
        // A dead-letter queue gets the event itself.
        send(
            &store,
            &later,
            arn,
            String::from_utf8_lossy(&job.payload).into_owned(),
            &job.region,
        );
    }
}

/// Sends a body to an SQS queue or another function, by its ARN. Others
/// (SNS, EventBridge) aren't here yet, so nothing is sent.
fn send(
    store: &Store,
    later: &mpsc::UnboundedSender<Later>,
    arn: &str,
    body: String,
    region: &str,
) {
    let parts: Vec<&str> = arn.split(':').collect();
    match parts.get(2).copied() {
        Some("sqs") => {
            if let Some(queue) = parts.get(5) {
                let message = queues::records::NewMessage {
                    body,
                    attributes: json!({}),
                    delay: None,
                    group: None,
                    dedup: None,
                };
                let _ = queues::records::send(store, queue, message, clock::now_millis());
            }
        }
        Some("lambda") => {
            let Some(name) = parts.get(6) else { return };
            let _ = later.send(Later {
                region: parts
                    .get(3)
                    .filter(|r| !r.is_empty())
                    .map_or(region, |r| r)
                    .to_owned(),
                name: (*name).to_owned(),
                qualifier: parts.get(7).map(|q| (*q).to_owned()),
                payload: body.into(),
                request_id: crate::protocol::request_id(),
                attempt: 0,
                sent: clock::now_millis(),
            });
        }
        _ => {}
    }
}
