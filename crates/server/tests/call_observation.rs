use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use futures_util::StreamExt;
use rusterisk_api::ChannelId;
use rusterisk_config::Config;
use rusterisk_server::{
    http::router, ControlError, Controller, EndpointKey, IncomingCall, IncomingTarget, Signal,
};
use rusterisk_test_support::Wait;
use serde_json::Value;
use tower::ServiceExt;

fn fail(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}
async fn open(app: &Router, path: &str) -> Result<axum::response::Response, ControlError> {
    let req = Request::builder()
        .uri(path)
        .header("Authorization", "Basic cmVhZGVyOnBhc3N3b3Jk")
        .body(Body::empty())
        .map_err(fail)?;
    Ok(app
        .clone()
        .oneshot(req)
        .await
        .unwrap_or_else(|never| match never {}))
}
async fn record(stream: &mut axum::body::BodyDataStream) -> Result<Value, ControlError> {
    let bytes = Wait::Ready
        .bounded(stream.next())
        .await
        .map_err(fail)?
        .ok_or(ControlError::Capacity)?
        .map_err(fail)?;
    assert!(bytes.ends_with(b"\n"));
    Ok(serde_json::from_slice(&bytes)?)
}
fn phones() -> Result<Config, ControlError> {
    Config::from_toml(
        r#"
[management]
username = "reader"
password = "password"
read_only = true
[extensions.101]
password = "desk-password"
[extensions.200]
password = "other-password"
"#,
    )
    .map_err(fail)
}

fn incoming(id: &str) -> Result<IncomingCall, ControlError> {
    Ok(IncomingCall {
        id: ChannelId::try_from(id.to_owned())?,
        endpoint: "101".into(),
        caller: "123".into(),
        context: "101".into(),
        extension: "200".into(),
        target: IncomingTarget::Dialplan,
    })
}

#[tokio::test]
async fn a_dropped_watch_preserves_the_call_and_each_watch_stops_at_its_generation(
) -> Result<(), ControlError> {
    let config = phones()?;
    let (controller, runner, _effects) = Controller::new(config, 6);
    let task = tokio::spawn(runner.run());
    let app = router(controller.clone());
    let result = async {
        let first = controller.incoming(incoming("selected")?).await?;
        controller.incoming(incoming("other")?).await?;
        let path = "/rusterisk/observe/channels/selected";
        let response = open(&app, path).await?;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "application/x-ndjson");
        let mut stream = response.into_body().into_data_stream();
        let initial = record(&mut stream).await?;
        assert_eq!(initial["type"], "snapshot");
        assert_eq!(initial["channels"].as_array().map(Vec::len), Some(1));
        assert_eq!(initial["channels"][0]["id"], "selected");
        assert_eq!(initial["channels"][0]["generation"], first.generation);
        let interrupted = open(&app, path).await?;
        drop(interrupted);
        controller
            .signal(Signal::PeerDirection {
                key: first.clone(),
                direction: rusterisk_core::PeerMediaDirection::SendOnly,
            })
            .await?;
        let held = record(&mut stream).await?;
        assert_eq!(held["event"], "changed");
        assert_eq!(held["channel"]["hold_source"], "peer");
        controller
            .signal(Signal::Terminated {
                key: first.clone(),
                cause: 16,
            })
            .await?;
        let mut ended = false;
        while !ended {
            let event = record(&mut stream).await?;
            assert_eq!(event["type"], "event");
            assert_eq!(event["channel"]["id"], "selected");
            assert_eq!(event["channel"]["generation"], first.generation);
            assert!(event["timestamp"]
                .as_str()
                .is_some_and(|s| s.parse::<jiff::Timestamp>().is_ok()));
            ended = event["event"] == "ended";
        }
        assert!(stream.next().await.is_none());
        assert_eq!(open(&app, path).await?.status(), StatusCode::NOT_FOUND);
        let replacement = controller.incoming(incoming("selected")?).await?;
        assert_ne!(first.generation, replacement.generation);
        assert_eq!(
            open(&app, "/rusterisk/observe/channels/other")
                .await?
                .status(),
            StatusCode::OK
        );
        Ok(())
    }
    .await;
    controller.shutdown();
    task.await.map_err(fail)??;
    result
}

#[tokio::test]
async fn an_endpoint_reader_detects_lag_and_releases_its_slot_on_disconnect(
) -> Result<(), ControlError> {
    let config = phones()?;
    let (controller, runner, _effects) = Controller::new(config, 4);
    let task = tokio::spawn(runner.run());
    let result = async {
        let app = router(controller.clone());
        let path = "/rusterisk/observe/endpoints/101";
        let anonymous = Request::builder()
            .uri(path)
            .body(Body::empty())
            .map_err(fail)?;
        assert_eq!(
            app.clone()
                .oneshot(anonymous)
                .await
                .unwrap_or_else(|never| match never {})
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let mut stream = open(&app, path).await?.into_body().into_data_stream();
        let initial = record(&mut stream).await?;
        assert_eq!(initial["endpoint"]["resource"], "101");
        assert_eq!(initial["channels"].as_array().map(Vec::len), Some(0));
        let call = controller.incoming(incoming("owned")?).await?;
        let created = record(&mut stream).await?;
        assert_eq!(created["channel"]["id"], "owned");
        assert_eq!(created["channel"]["generation"], call.generation);
        assert_eq!(created["event"], "started");
        for index in 0..150 {
            use rusterisk_core::ContactPresence;
            let present = index % 2 == 0;
            controller
                .signal(Signal::EndpointContact {
                    key: EndpointKey {
                        resource: "101".into(),
                        generation: 1,
                    },
                    presence: if present {
                        ContactPresence::Present
                    } else {
                        ContactPresence::Absent
                    },
                })
                .await?;
            Wait::Ready
                .bounded(async {
                    loop {
                        let mut check = open(&app, path).await?.into_body().into_data_stream();
                        if record(&mut check).await?["endpoint"]["available"] == present {
                            return Ok::<_, ControlError>(());
                        }
                    }
                })
                .await
                .map_err(fail)??;
        }
        let gap = record(&mut stream).await?;
        assert_eq!(gap["type"], "gap");
        assert_eq!(gap["reason"], "reader_lagged");
        assert!(gap["skipped"].as_u64().is_some_and(|n| n > 0));
        assert!(stream.next().await.is_none());
        let mut watches = Vec::new();
        for _ in 0..64 {
            let response = open(&app, path).await?;
            assert_eq!(response.status(), StatusCode::OK);
            watches.push(response);
        }
        assert_eq!(
            open(&app, path).await?.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(watches);
        assert_eq!(open(&app, path).await?.status(), StatusCode::OK);
        assert_eq!(
            open(&app, "/rusterisk/observe/channels/owned")
                .await?
                .status(),
            StatusCode::OK
        );
        Ok(())
    }
    .await;
    controller.shutdown();
    task.await.map_err(fail)??;
    result
}
