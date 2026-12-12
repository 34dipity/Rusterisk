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
            context: "101".into(),
            extension: "700".into(),
            target: rusterisk_server::IncomingTarget::Dialplan,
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
