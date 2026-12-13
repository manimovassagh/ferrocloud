//! The container engine module against a real engine. Needs one (Docker
//! or another with Docker's API): CI has Docker. Where none answers, the
//! tests say so and pass, so `cargo test` works on any computer.
//!
//! The image comes from `FERROCLOUD_IMAGE_REGISTRY` when it's set (a
//! mirror of Docker Hub's official images), else Docker Hub.

use ferrocloud::engine::{Engine, LABEL, RESOURCE_LABEL, SERVICE_LABEL, Spec};

async fn engine() -> Option<Engine> {
    let engine = Engine::from_env();
    match engine.ping().await {
        Ok(()) => Some(engine),
        Err(e) => {
            eprintln!("no container engine, so not tested: {e}");
            None
        }
    }
}

fn image(name: &str) -> String {
    match std::env::var("FERROCLOUD_IMAGE_REGISTRY") {
        Ok(registry) if !registry.is_empty() => {
            format!("{}/{name}", registry.trim_end_matches('/'))
        }
        _ => name.to_owned(),
    }
}

#[tokio::test]
async fn runs_a_labelled_container_and_cleans_up() {
    let Some(engine) = engine().await else { return };
    let image = image("alpine:3.22");
    if !engine.has_image(&image).await.unwrap() {
        let mut last = 0;
        engine.pull(&image, |p| last = p).await.unwrap();
        assert_eq!(last, 100);
    }
    assert!(engine.has_image(&image).await.unwrap());

    let name = format!("ferrocloud-test-{}", std::process::id());
    let volume = format!("{name}-data");
    engine.ensure_network("ferrocloud-test").await.unwrap();
    engine.ensure_network("ferrocloud-test").await.unwrap();
    engine
        .create_volume(&volume, &[(SERVICE_LABEL.into(), "test".into())])
        .await
        .unwrap();
    let spec = Spec {
        name: name.clone(),
        image: image.clone(),
        env: vec!["GREETING=hello".into()],
        labels: vec![
            (SERVICE_LABEL.into(), "test".into()),
            (RESOURCE_LABEL.into(), name.clone()),
        ],
        command: Some(vec![
            "sh".into(),
            "-c".into(),
            "nc -lk -p 8080 -e echo hi & sleep 600".into(),
        ]),
        ports: vec![(8080, None)],
        volumes: vec![(volume.clone(), "/data".into())],
        health: Some("test -f /data/ready".into()),
        network: Some(("ferrocloud-test".into(), vec!["greeter".into()])),
        ..Spec::default()
    };
    let id = engine.create(&spec).await.unwrap();
    engine
        .put_files(&id, "/data", &[("ready", b"yes\n")])
        .await
        .unwrap();
    engine.start(&id).await.unwrap();

    let mut state = engine.inspect(&name).await.unwrap().unwrap();
    for _ in 0..30 {
        if state.ready() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        state = engine.inspect(&id).await.unwrap().unwrap();
    }
    assert!(state.ready(), "not ready: {state:?}");
    assert!(state.published(8080).is_some_and(|p| p > 0));

    let ran = engine
        .exec(
            &id,
            &[
                "sh",
                "-c",
                "echo $GREETING; cat /data/ready; echo oops >&2; exit 3",
            ],
        )
        .await
        .unwrap();
    assert_eq!(ran.code, 3);
    assert_eq!(ran.out, "hello\nyes\n");
    assert_eq!(ran.err, "oops\n");

    let listed = engine
        .list(&format!("{RESOURCE_LABEL}={name}"))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, name);
    assert_eq!(listed[0].label(LABEL), Some("1"));
    assert!(engine.stats(&id).await.unwrap()["memory_stats"].is_object());

    engine.pause(&id).await.unwrap();
    assert_eq!(engine.inspect(&id).await.unwrap().unwrap().status, "paused");
    engine.unpause(&id).await.unwrap();
    engine.stop(&id, 1).await.unwrap();
    assert!(!engine.inspect(&id).await.unwrap().unwrap().running());
    engine.remove(&id).await.unwrap();
    engine.remove(&id).await.unwrap();
    assert!(engine.inspect(&id).await.unwrap().is_none());
    assert!(
        engine
            .volumes(&format!("{SERVICE_LABEL}=test"))
            .await
            .unwrap()
            .contains(&volume)
    );
    engine.remove_volume(&volume).await.unwrap();
    engine.remove_volume(&volume).await.unwrap();
}
