use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use rusterisk_config::Config;
use rusterisk_core::ContactPresence;
use rusterisk_server::{
    http::router, ControlError, Controller, EndpointKey, IncomingCall, IncomingTarget, Signal,
};
use rusterisk_test_support::Wait;
use serde_json::Value;
use tower::ServiceExt;

const SETTINGS: &str = r#"
[management]
username = "reader"
password = "password"
read_only = true
[extensions.101]
password = "first-password"
[extensions.102]
password = "second-password"
[trunks.line]
username = "carrier"
password = "line-password"
contact = "sip:gateway@127.0.0.1:5061"
"#;

async fn read(app: &Router, path: &str, expected: StatusCode) -> Result<Value, ControlError> {
    let mut request = Request::get(path);
    if expected != StatusCode::UNAUTHORIZED {
        request = request.header("Authorization", "Basic cmVhZGVyOnBhc3N3b3Jk");
    }
    let response = app
        .clone()
        .oneshot(
            request
                .body(Body::empty())
                .map_err(|error| ControlError::Adapter(error.to_string()))?,
        )
        .await
        .unwrap_or_else(|never| match never {});
    assert_eq!(response.status(), expected);
    let body = axum::body::to_bytes(response.into_body(), 16384)
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    Ok(serde_json::from_slice(&body)?)
}

async fn fixture(
    run: impl AsyncFnOnce(&Controller, &Router) -> Result<(), ControlError>,
) -> Result<(), ControlError> {
    let config = Config::from_toml(SETTINGS).map_err(ControlError::Configuration)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let app = router(controller.clone());
    let task = tokio::spawn(runner.run());
    let result = Wait::Ready.bounded(run(&controller, &app)).await;
    controller.shutdown();
    task.await
        .map_err(|error| ControlError::Adapter(error.to_string()))??;
    result.map_err(|error| ControlError::Adapter(error.to_string()))?
}

#[tokio::test]
async fn endpoint_reports_require_management_access_and_separate_static_contacts(
) -> Result<(), ControlError> {
    fixture(async |_, app| {
        let path = "/rusterisk/diagnostics/endpoints";
        read(app, path, StatusCode::UNAUTHORIZED).await?;
        read(app, &format!("{path}/missing"), StatusCode::NOT_FOUND).await?;
        let endpoints = read(app, path, StatusCode::OK).await?;
        assert_eq!(endpoints.as_array().map(Vec::len), Some(3));
        assert_eq!(endpoints[0]["resource"], "101");
        assert_eq!(endpoints[0]["available"], false);
        let line = read(app, &format!("{path}/line"), StatusCode::OK).await?;
        assert_eq!(line, endpoints[2]);
        assert_eq!(line["static_contact"], true);
        assert_eq!(line["available"], true);
        assert_eq!(line["registration"], "absent");
        assert!(!endpoints.to_string().contains("password"));
        Ok(())
    })
    .await
}

#[tokio::test]
async fn registration_changes_do_not_remove_the_current_leg() -> Result<(), ControlError> {
    fixture(async |controller, app| {
        let call = controller
            .incoming(IncomingCall {
                id: "caller".to_owned().try_into()?,
                endpoint: "101".into(),
                caller: "102".into(),
                context: "101".into(),
                extension: "102".into(),
                target: IncomingTarget::Dialplan,
            })
            .await?;
        let legs = "/rusterisk/diagnostics/channels";
        read(app, legs, StatusCode::UNAUTHORIZED).await?;
        let current = read(app, legs, StatusCode::OK).await?;
        assert_eq!(current.as_array().map(Vec::len), Some(2));
        let caller = read(app, &format!("{legs}/caller"), StatusCode::OK).await?;
        assert_eq!(caller["endpoint"], "101");
        assert!(current
            .as_array()
            .is_some_and(|list| list.contains(&caller)));
        let path = "/rusterisk/diagnostics/endpoints/101";
        for (generation, presence, expected) in [
            (1, ContactPresence::Present, true),
            (2, ContactPresence::Absent, true),
            (1, ContactPresence::Absent, false),
        ] {
            controller
                .signal(Signal::EndpointContact {
                    key: EndpointKey {
                        resource: "101".into(),
                        generation,
                    },
                    presence,
                })
                .await?;
            loop {
                let endpoint = read(app, path, StatusCode::OK).await?;
                assert_eq!(endpoint["channel_ids"], serde_json::json!(["caller"]));
                if endpoint["available"] == expected {
                    break;
                }
            }
        }
        controller
            .signal(Signal::Terminated {
                key: call,
                cause: 16,
            })
            .await?;
        while read(app, path, StatusCode::OK).await?["channel_ids"] != serde_json::json!([]) {
            tokio::task::yield_now().await;
        }
        Ok(())
    })
    .await
}
