use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
    Router,
};
use base64::Engine;
use futures_util::StreamExt;
use rusterisk_config::Config;
use rusterisk_server::{http::router, Controller};
use rusterisk_test_support::Wait;
use std::io;
use tower::ServiceExt;

#[path = "call_api/media.rs"]
mod media;
#[path = "call_api/node.rs"]
mod node;

const SETTINGS: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
[applications.desk]
password = "desk-pass"
destinations = ["102"]
originate_from = ["101"]
[[routes]]
from = ["101"]
number = "700"
application = "desk"
destination = "101"
"#;

async fn get(app: &Router, path: &str, login: Option<&str>) -> io::Result<Response> {
    let mut request = Request::get(path);
    if let Some(login) = login {
        let encoded = base64::engine::general_purpose::STANDARD.encode(login);
        request = request.header("Authorization", format!("Basic {encoded}"));
    }
    app.clone()
        .oneshot(request.body(Body::empty()).map_err(io::Error::other)?)
        .await
        .map_err(io::Error::other)
}

#[tokio::test]
async fn app_events_require_header_credentials_and_start_with_a_line_of_current_calls(
) -> io::Result<()> {
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    for login in [None, Some("desk:wrong"), Some("101:sample-a")] {
        assert_eq!(
            get(&app, "/events", login).await?.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert!(!get(&app, "/events?api_key=desk:desk-pass", None)
        .await?
        .status()
        .is_success());
    let response = get(&app, "/events", Some("desk:desk-pass")).await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/x-ndjson");
    assert_eq!(response.headers()["cache-control"], "no-store");
    let mut stream = response.into_body().into_data_stream();
    let first = Wait::Ready
        .bounded(stream.next())
        .await
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Missing initial snapshot"))?
        .map_err(io::Error::other)?;
    assert_eq!(first.last(), Some(&b'\n'));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&first)?,
        serde_json::json!({"event":"snapshot", "calls":[]})
    );
    controller.shutdown();
    assert!(Wait::Shutdown
        .bounded(stream.next())
        .await
        .map_err(io::Error::other)?
        .is_none());
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn a_replacement_stream_takes_over_without_replaying_queued_updates_to_the_old_reader(
) -> io::Result<()> {
    use rusterisk_api::calls::{CallEvent, CallState};
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let (incoming, mut previous) = first_call(&app, &controller).await?;
    let response = request(
        &app,
        "PUT",
        &format!("/calls/{}/destination", incoming.id.as_str()),
        "desk:desk-pass",
        r#"{"destination":"102"}"#,
    )
    .await?;
    let current = snapshot(response).await?;
    assert_eq!(current.state, CallState::Ringing);
    let mut replacement = get(&app, "/events", Some("desk:desk-pass"))
        .await?
        .into_body()
        .into_data_stream();
    let first = next_event(&mut replacement).await?;
    let retired = Wait::Ready
        .bounded(previous.next())
        .await
        .map_err(io::Error::other)?;
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    assert!(matches!(first, CallEvent::Snapshot { calls } if calls == [current]));
    assert!(retired.is_none());
    Ok(())
}

#[tokio::test]
async fn a_delayed_destination_cannot_redirect_a_reused_incoming_dialog() -> io::Result<()> {
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let task = tokio::spawn(runner.run());
    let (prior, stream) = first_call(&app, &controller).await?;
    let path = format!("/calls/{}", prior.id.as_str());
    assert_eq!(
        request(&app, "DELETE", &path, "desk:desk-pass", "")
            .await?
            .status(),
        StatusCode::NO_CONTENT
    );
    drop(stream);
    assert!(matches!(
        effects.try_recv(),
        Ok(rusterisk_server::Effect::Release { .. })
    ));
    let (current, _stream) = first_call(&app, &controller).await?;
    assert_ne!(prior.id, current.id);
    let stale = request(
        &app,
        "PUT",
        &format!("{path}/destination"),
        "desk:desk-pass",
        r#"{"destination":"102"}"#,
    )
    .await?;
    assert_eq!(stale.status(), StatusCode::NOT_FOUND);
    let response = get(
        &app,
        &format!("/calls/{}", current.id.as_str()),
        Some("desk:desk-pass"),
    )
    .await?;
    assert_eq!(snapshot(response).await?, current);
    assert!(effects.try_recv().is_err());
    controller.shutdown();
    task.await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn runtime_reports_the_running_phone_version_and_one_start_time() -> io::Result<()> {
    let config = Config::from_toml(&format!(
        "{SETTINGS}\n[management]\nusername = 'reader'\npassword = 'read-only'\nread_only = true\n"
    ))
    .map_err(io::Error::other)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let task = tokio::spawn(runner.run());
    let path = "/rusterisk/diagnostics/runtime";
    assert_eq!(
        get(&app, path, Some("desk:desk-pass")).await?.status(),
        StatusCode::UNAUTHORIZED
    );
    let mut start = None;
    for _ in 0..2 {
        let response = get(&app, path, Some("reader:read-only")).await?;
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 16384)
            .await
            .map_err(io::Error::other)?;
        let report: serde_json::Value = serde_json::from_slice(&bytes)?;
        assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
        let time = report["startup_time"]
            .as_str()
            .ok_or_else(|| io::Error::other("Missing startup time"))?;
        time.parse::<jiff::Timestamp>().map_err(io::Error::other)?;
        assert_eq!(start.get_or_insert_with(|| time.to_owned()), time);
    }
    controller.shutdown();
    task.await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn the_phone_service_has_no_asterisk_http_routes() -> io::Result<()> {
    let text = format!("{SETTINGS}\n[management]\nusername = \"admin\"\npassword = \"manager\"\n");
    let config = Config::from_toml(&text).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let (media, _hub, _notices) = rusterisk_server::media::MediaHub::new(8);
    let app = rusterisk_server::http::router_with_media(controller.clone(), media);
    let running = tokio::spawn(runner.run());
    for path in [
        "/media/unclaimed",
        "/ari/events",
        "/ari/asterisk/ping",
        "/ari/api-docs/resources.json",
        "/ari/channels",
        "/ari/recordings/stored",
    ] {
        assert_eq!(
            get(&app, path, Some("admin:manager")).await?.status(),
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        request(&app, "POST", "/ari/channels", "admin:manager", "{}")
            .await?
            .status(),
        StatusCode::NOT_FOUND
    );
    assert!(effects.try_recv().is_err());
    controller.shutdown();
    running
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn call_routing_does_not_authorize_media_and_the_phone_must_answer_first() -> io::Result<()> {
    for (settings, status) in [
        ("", StatusCode::FORBIDDEN),
        ("media = true", StatusCode::CONFLICT),
    ] {
        let text = SETTINGS.replace(
            "[applications.desk]",
            &format!("[applications.desk]\n{settings}"),
        );
        let config = Config::from_toml(&text).map_err(io::Error::other)?;
        let (controller, runner, mut effects) = Controller::new(config, 8);
        let app = router(controller.clone());
        let running = tokio::spawn(runner.run());
        let response = request(&app, "PUT", "/calls/order-1", "desk:desk-pass", DIAL).await?;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(matches!(
            effects.try_recv(),
            Ok(rusterisk_server::Effect::Start { .. })
        ));
        for body in [
            r#"{"operation":"send_digits","side":"destination","digits":"1"}"#,
            r#"{"operation":"play","side":"source","sound":"hello"}"#,
            r#"{"operation":"record","name":"visit"}"#,
        ] {
            let result =
                request(&app, "POST", "/calls/order-1/media", "desk:desk-pass", body).await?;
            assert_eq!(result.status(), status);
        }
        assert!(effects.try_recv().is_err());
        controller.shutdown();
        Wait::Shutdown
            .bounded(running)
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
    }
    Ok(())
}

#[tokio::test]
async fn replacing_an_app_password_closes_its_stream_before_another_call() -> io::Result<()> {
    use futures_util::FutureExt;
    let config = |password| -> io::Result<Config> {
        let mut config = Config::from_toml(&SETTINGS.replace("desk-pass", password))
            .map_err(io::Error::other)?;
        config.http.bind.set_port(0);
        config.transports[0].bind.set_port(0);
        Ok(config)
    };
    let data = tempfile::tempdir()?;
    let server =
        rusterisk_server::runtime::Server::bind(config("desk-pass")?, 8, data.path().to_owned())
            .await
            .map_err(io::Error::other)?;
    let controller = server.controller();
    let app = router(controller.clone());
    let running = tokio::spawn(server.run());
    let mut stream = get(&app, "/events", Some("desk:desk-pass"))
        .await?
        .into_body()
        .into_data_stream();
    let first = next_event(&mut stream).await?;
    assert!(matches!(
        first,
        rusterisk_api::calls::CallEvent::Snapshot { .. }
    ));
    controller
        .reload(config("changed")?)
        .await
        .map_err(io::Error::other)?;
    let closed = matches!(stream.next().now_or_never(), Some(None));
    let stale = get(&app, "/events", Some("desk:desk-pass")).await?.status();
    let current = get(&app, "/events", Some("desk:changed")).await?.status();
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    assert_eq!(stale, StatusCode::UNAUTHORIZED);
    assert_eq!(current, StatusCode::OK);
    assert!(closed);
    Ok(())
}

#[tokio::test]
async fn openapi_exposes_the_call_contract_without_access_to_call_data() -> io::Result<()> {
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let response = get(&app, "/openapi.json", None).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 128 * 1024)
        .await
        .map_err(io::Error::other)?;
    let spec: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(spec, rusterisk_api::calls::openapi());
    assert!(!spec.to_string().contains("desk-pass"));
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn a_refused_call_can_use_the_same_id_when_capacity_returns() -> io::Result<()> {
    use rusterisk_server::{Effect, Signal};
    let directory = tempfile::tempdir()?;
    let (port, worker) =
        rusterisk_server::storage::StorageWorker::start(directory.path().to_owned())
            .await
            .map_err(io::Error::other)?;
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 2);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.with_storage(port).map_err(io::Error::other)?.run());
    let place = |path| request(&app, "PUT", path, "desk:desk-pass", DIAL);
    assert_eq!(place("/calls/active").await?.status(), StatusCode::OK);
    let Ok(Effect::Start { key, .. }) = effects.try_recv() else {
        return Err(io::Error::other("Missing first call"));
    };
    assert_eq!(
        place("/calls/waiting").await?.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(place("/calls/active").await?.status(), StatusCode::OK);
    assert!(effects.try_recv().is_err());
    let end = request(&app, "DELETE", "/calls/active", "desk:desk-pass", "").await?;
    assert_eq!(end.status(), StatusCode::NO_CONTENT);
    assert!(matches!(effects.try_recv(), Ok(Effect::Release { key: released }) if released == key));
    controller
        .signal(Signal::MediaReleased { key })
        .await
        .map_err(io::Error::other)?;
    Wait::Ready
        .bounded(controller.wait_until_idle())
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    let first = place("/calls/waiting").await?.status();
    let second = place("/calls/waiting").await?.status();
    let started = matches!(effects.try_recv(), Ok(Effect::Start { .. }));
    assert!(effects.try_recv().is_err());
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    worker.close().await.map_err(io::Error::other)?;
    assert_eq!([first, second], [StatusCode::OK; 2]);
    assert!(started);
    Ok(())
}

#[tokio::test]
async fn restarting_with_the_same_store_never_redials_an_existing_request() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    for expected in [StatusCode::OK, StatusCode::CONFLICT] {
        let (port, worker) =
            rusterisk_server::storage::StorageWorker::start(directory.path().to_owned())
                .await
                .map_err(io::Error::other)?;
        let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
        let (controller, runner, mut effects) = Controller::new(config, 8);
        let app = router(controller.clone());
        let running = tokio::spawn(runner.with_storage(port).map_err(io::Error::other)?.run());
        let originate = |body| request(&app, "PUT", "/calls/restart", "desk:desk-pass", body);
        if expected == StatusCode::OK {
            assert_eq!(
                originate(r#"{"from":"101","number":"901"}"#)
                    .await?
                    .status(),
                StatusCode::FORBIDDEN
            );
        }
        for _ in 0..2 {
            assert_eq!(originate(DIAL).await?.status(), expected);
        }
        if expected == StatusCode::OK {
            assert!(matches!(
                effects.try_recv(),
                Ok(rusterisk_server::Effect::Start { .. })
            ));
        }
        assert!(effects.try_recv().is_err());
        controller.shutdown();
        Wait::Shutdown
            .bounded(running)
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        worker.close().await.map_err(io::Error::other)?;
    }
    Ok(())
}

#[tokio::test]
async fn a_hangup_during_reservation_stops_both_pending_requests_and_their_retry() -> io::Result<()>
{
    use futures_util::FutureExt;
    let directory = tempfile::tempdir()?;
    let (port, worker) =
        rusterisk_server::storage::StorageWorker::start(directory.path().to_owned())
            .await
            .map_err(io::Error::other)?;
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 4);
    let runner = runner.with_storage(port).map_err(io::Error::other)?;
    let app = router(controller.clone());
    let path = "/calls/queued";
    let place = || request(&app, "PUT", path, "desk:desk-pass", DIAL);
    let end = || request(&app, "DELETE", path, "desk:desk-pass", "");
    let first = place();
    let second = place();
    let hangup = end();
    tokio::pin!(first, second, hangup);

    // Queue both preparations and the hangup before control can deliver a storage result.
    assert!(first.as_mut().now_or_never().is_none());
    assert!(second.as_mut().now_or_never().is_none());
    assert!(hangup.as_mut().now_or_never().is_none());
    let running = tokio::spawn(runner.run());
    let ended = hangup.await?.status();
    let placed = [first.await?, second.await?, place().await?];
    let state = get(&app, path, Some("desk:desk-pass")).await?.status();
    let repeated = end().await?.status();
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    worker.close().await.map_err(io::Error::other)?;
    assert_eq!([ended, repeated], [StatusCode::NO_CONTENT; 2]);
    for (response, reason) in placed.into_iter().zip([
        "Call cancelled before dialing",
        "Call cancelled before dialing",
        "Call identifier already in use",
    ]) {
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(response.headers()["content-type"], "application/json");
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .map_err(io::Error::other)?;
        let error: rusterisk_api::ApiError = serde_json::from_slice(&body)?;
        assert_eq!(error.message, reason);
    }
    assert_eq!(state, StatusCode::NOT_FOUND);
    assert!(effects.try_recv().is_err());
    Ok(())
}

#[tokio::test]
async fn a_pending_hangup_only_cancels_the_matching_app_and_call_id() -> io::Result<()> {
    use futures_util::FutureExt;
    let settings = format!(
        r#"{SETTINGS}
[applications.support]
password = "support-pass"
destinations = ["102"]
originate_from = ["101"]
"#
    );
    let config = Config::from_toml(&settings).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let path = "/calls/shared";
    let other = "/calls/other";
    let reception = "desk:desk-pass";
    let support = "support:support-pass";
    let first = request(&app, "PUT", path, reception, DIAL);
    let another_id = request(&app, "PUT", other, reception, DIAL);
    let another_app = request(&app, "PUT", path, support, DIAL);
    let hangup = request(&app, "DELETE", path, reception, "");
    tokio::pin!(first, another_id, another_app, hangup);
    assert!(first.as_mut().now_or_never().is_none());
    assert!(another_id.as_mut().now_or_never().is_none());
    assert!(another_app.as_mut().now_or_never().is_none());
    assert!(hangup.as_mut().now_or_never().is_none());
    let running = tokio::spawn(runner.run());
    let ended = hangup.await?.status();
    let cancelled = first.await?.status();
    let left = another_id.await?.status();
    let right = another_app.await?.status();
    let calls = [
        get(&app, path, Some(reception)).await?.status(),
        get(&app, other, Some(reception)).await?.status(),
        get(&app, path, Some(support)).await?.status(),
    ];
    let mut starts = 0;
    while let Ok(effect) = effects.try_recv() {
        assert!(matches!(effect, rusterisk_server::Effect::Start { .. }));
        starts += 1;
    }
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    assert_eq!(ended, StatusCode::NO_CONTENT);
    assert_eq!(cancelled, StatusCode::CONFLICT);
    assert_eq!([left, right], [StatusCode::OK; 2]);
    assert_eq!(
        calls,
        [StatusCode::NOT_FOUND, StatusCode::OK, StatusCode::OK]
    );
    assert_eq!(starts, 2);
    Ok(())
}

#[tokio::test]
async fn a_delayed_retry_after_hangup_never_rings_the_origin_again() -> io::Result<()> {
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let path = "/calls/booking";
    let originate = || request(&app, "PUT", path, "desk:desk-pass", DIAL);
    assert_eq!(originate().await?.status(), StatusCode::OK);
    assert!(matches!(
        effects.try_recv(),
        Ok(rusterisk_server::Effect::Start { .. })
    ));
    assert_eq!(
        request(&app, "DELETE", path, "desk:desk-pass", "")
            .await?
            .status(),
        StatusCode::NO_CONTENT
    );
    assert!(matches!(
        effects.try_recv(),
        Ok(rusterisk_server::Effect::Release { .. })
    ));
    let replay = originate().await?;
    assert_eq!(replay.status(), StatusCode::OK);
    assert_eq!(
        snapshot(replay).await?.state,
        rusterisk_api::calls::CallState::Ended
    );
    assert!(effects.try_recv().is_err());
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

const DIAL: &str = r#"{"from":"101","number":"102"}"#;

#[tokio::test]
async fn an_originating_app_can_only_ring_an_allowed_pair_once_per_id() -> io::Result<()> {
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let originate = |body| request(&app, "PUT", "/calls/order-1", "desk:desk-pass", body);
    for invalid in [
        r#"{"from":"102","number":"102"}"#,
        r#"{"from":"101","number":"901"}"#,
        r#"{"from":"101","number":"700"}"#,
    ] {
        assert_eq!(originate(invalid).await?.status(), StatusCode::FORBIDDEN);
    }
    assert!(effects.try_recv().is_err());
    for _ in 0..2 {
        let response = originate(DIAL).await?;
        assert_eq!(response.status(), StatusCode::OK);
        let accepted = snapshot(response).await?;
        assert_eq!(accepted.id.as_str(), "order-1");
        assert_eq!(accepted.from, "101");
        assert_eq!(accepted.number, "102");
        assert_eq!(accepted.state, rusterisk_api::calls::CallState::Calling);
    }
    let Ok(rusterisk_server::Effect::Start { key, endpoint, .. }) = effects.try_recv() else {
        return Err(io::Error::other("Missing first phone"));
    };
    assert_ne!(key.id.as_str(), "order-1");
    assert!(endpoint.ends_with("101"));
    assert_eq!(
        originate(r#"{"from":"101","number":"901"}"#)
            .await?
            .status(),
        StatusCode::CONFLICT
    );
    assert!(effects.try_recv().is_err());
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn deleting_a_call_twice_releases_the_only_live_leg_once() -> io::Result<()> {
    use rusterisk_api::calls::{CallEvent, CallState};
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let (incoming, mut stream) = first_call(&app, &controller).await?;
    let path = format!("/calls/{}", incoming.id.as_str());
    for _ in 0..2 {
        let response = request(&app, "DELETE", &path, "desk:desk-pass", "").await?;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
    assert!(
        matches!(next_event(&mut stream).await?, CallEvent::Updated { call } if call.id == incoming.id && call.state == CallState::Ended)
    );
    assert!(matches!(
        effects.try_recv(),
        Ok(rusterisk_server::Effect::Release { .. })
    ));
    assert!(effects.try_recv().is_err());
    assert_eq!(
        get(&app, &path, Some("desk:desk-pass")).await?.status(),
        StatusCode::NOT_FOUND
    );
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    login: &str,
    body: &str,
) -> io::Result<Response> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(login);
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("Authorization", format!("Basic {encoded}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .map_err(io::Error::other)?;
    app.clone().oneshot(request).await.map_err(io::Error::other)
}

#[tokio::test]
async fn destination_choice_is_scoped_and_retrying_it_never_rings_twice() -> io::Result<()> {
    use rusterisk_api::calls::{CallEvent, CallState};
    let config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, mut effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let (incoming, mut stream) = first_call(&app, &controller).await?;
    let path = format!("/calls/{}/destination", incoming.id.as_str());
    let choose = |text| request(&app, "PUT", &path, "desk:desk-pass", text);
    assert_eq!(
        choose(r#"{"destination":"101"}"#).await?.status(),
        StatusCode::FORBIDDEN
    );
    assert!(effects.try_recv().is_err());
    for _ in 0..2 {
        let response = choose(r#"{"destination":"102"}"#).await?;
        assert_eq!(response.status(), StatusCode::OK);
        let current = snapshot(response).await?;
        assert_eq!(current.id, incoming.id);
        assert_eq!(current.destination.as_deref(), Some("102"));
        assert_eq!(current.state, CallState::Ringing);
    }
    assert!(
        matches!(next_event(&mut stream).await?, CallEvent::Updated { call } if call.id == incoming.id && call.destination.as_deref() == Some("102"))
    );
    assert!(
        matches!(effects.try_recv(), Ok(rusterisk_server::Effect::Start { endpoint, .. }) if endpoint.ends_with("102"))
    );
    assert!(effects.try_recv().is_err());
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

async fn first_call(
    app: &Router,
    controller: &Controller,
) -> io::Result<(
    rusterisk_api::calls::CallSnapshot,
    axum::body::BodyDataStream,
)> {
    let mut stream = get(app, "/events", Some("desk:desk-pass"))
        .await?
        .into_body()
        .into_data_stream();
    assert!(
        matches!(next_event(&mut stream).await?, rusterisk_api::calls::CallEvent::Snapshot { calls } if calls.is_empty())
    );
    controller
        .incoming(rusterisk_server::IncomingCall {
            id: "inbound-dialog"
                .to_string()
                .try_into()
                .map_err(io::Error::other)?,
            endpoint: "101".into(),
            caller: "display".into(),
            extension: "700".into(),
        })
        .await
        .map_err(io::Error::other)?;
    let rusterisk_api::calls::CallEvent::Incoming { call } = next_event(&mut stream).await? else {
        return Err(io::Error::other("Missing incoming call"));
    };
    Ok((call, stream))
}

async fn next_event(
    stream: &mut axum::body::BodyDataStream,
) -> io::Result<rusterisk_api::calls::CallEvent> {
    let bytes = Wait::Ready
        .bounded(stream.next())
        .await
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Call stream ended"))?
        .map_err(io::Error::other)?;
    assert_eq!(bytes.last(), Some(&b'\n'));
    Ok(serde_json::from_slice(&bytes)?)
}

async fn snapshot(response: Response) -> io::Result<rusterisk_api::calls::CallSnapshot> {
    let body = axum::body::to_bytes(response.into_body(), 16384)
        .await
        .map_err(io::Error::other)?;
    Ok(serde_json::from_slice(&body)?)
}

#[tokio::test]
async fn only_the_assigned_app_can_read_an_incoming_call_by_id() -> io::Result<()> {
    let config = Config::from_toml(&format!(
        "{SETTINGS}\n[applications.other]\npassword = \"other-pass\"\ndestinations = [\"102\"]"
    ))
    .map_err(io::Error::other)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let running = tokio::spawn(runner.run());
    let (incoming, _stream) = first_call(&app, &controller).await?;
    let path = format!("/calls/{}", incoming.id.as_str());
    let response = get(&app, &path, Some("desk:desk-pass")).await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(snapshot(response).await?, incoming);
    assert_eq!(
        get(&app, &path, Some("other:other-pass")).await?.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/calls/inbound-dialog", Some("desk:desk-pass"))
            .await?
            .status(),
        StatusCode::NOT_FOUND
    );
    controller.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}
