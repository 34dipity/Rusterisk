use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use base64::Engine;
use http_body_util::BodyExt;
use rusterisk_config::Config;
use rusterisk_server::{http::router, ControlError, Controller};
use tower::ServiceExt;

#[tokio::test]
async fn every_declared_operation_authenticates_and_denies_read_only_writes(
) -> Result<(), ControlError> {
    let (controller, runner, _effects) = Controller::new(config()?, 8);
    let task = tokio::spawn(runner.run());
    let app = router(controller.clone());
    let result = async {
        for operation in rusterisk_api::MANAGEMENT_OPERATIONS {
            let op = operation.metadata();
            let path = op
                .path
                .split('/')
                .map(|part| if part.starts_with('{') { "probe" } else { part })
                .collect::<Vec<_>>()
                .join("/");
            for (user, status) in [
                (None, StatusCode::UNAUTHORIZED),
                (Some("reader"), StatusCode::FORBIDDEN),
            ] {
                if user.is_some() && op.method == rusterisk_api::Method::Get {
                    continue;
                }
                let response = app
                    .clone()
                    .oneshot(request(op.method.upper(), &path, user)?)
                    .await
                    .unwrap_or_else(|error| match error {});
                assert_eq!(response.status(), status, "{}", op.id);
                let bytes = response
                    .into_body()
                    .collect()
                    .await
                    .map_err(|error| ControlError::Adapter(error.to_string()))?
                    .to_bytes();
                let error: rusterisk_api::ApiError = serde_json::from_slice(&bytes)?;
                assert!(!error.message.is_empty(), "{}", op.id);
            }
        }
        Ok(())
    }
    .await;
    controller.shutdown();
    task.await
        .map_err(|error| ControlError::Adapter(error.to_string()))??;
    result
}

fn config() -> Result<Config, ControlError> {
    Config::from_toml(
        r#"
[extensions.101]
password = "phone"
[management]
username = "reader"
password = "password"
read_only = true
"#,
    )
    .map_err(|error| ControlError::Adapter(error.to_string()))
}

fn request(method: &str, path: &str, user: Option<&str>) -> Result<Request<Body>, ControlError> {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(user) = user {
        request = request.header(
            "Authorization",
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:password"))
            ),
        );
    }
    request
        .body(Body::empty())
        .map_err(|error| ControlError::Adapter(error.to_string()))
}

#[tokio::test]
async fn authentication_origin_and_read_only_permissions_apply_to_all_resources(
) -> Result<(), ControlError> {
    let (controller, runner, _effects) = Controller::new(config()?, 8);
    let task = tokio::spawn(runner.run());
    let app = router(controller.clone());
    assert_eq!(
        app.clone()
            .oneshot(request("GET", "/rusterisk/diagnostics/runtime", None)?)
            .await
            .unwrap_or_else(|error| match error {})
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.clone()
            .oneshot(request(
                "GET",
                "/rusterisk/diagnostics/runtime",
                Some("reader")
            )?)
            .await
            .unwrap_or_else(|error| match error {})
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.clone()
            .oneshot(request(
                "POST",
                "/rusterisk/configuration/reload",
                Some("reader")
            )?)
            .await
            .unwrap_or_else(|error| match error {})
            .status(),
        StatusCode::FORBIDDEN
    );
    let mut wrong_origin = request("GET", "/rusterisk/diagnostics/runtime", Some("reader"))?;
    wrong_origin.headers_mut().insert(
        "Origin",
        "https://untrusted.example".parse().map_err(
            |error: axum::http::header::InvalidHeaderValue| {
                ControlError::Adapter(error.to_string())
            },
        )?,
    );
    assert_eq!(
        app.oneshot(wrong_origin)
            .await
            .unwrap_or_else(|error| match error {})
            .status(),
        StatusCode::FORBIDDEN
    );
    controller.shutdown();
    task.await
        .map_err(|error| ControlError::Adapter(error.to_string()))??;
    Ok(())
}

#[tokio::test]
async fn capabilities_list_native_operations_and_only_compared_phone_paths(
) -> Result<(), ControlError> {
    let (controller, runner, _effects) = Controller::new(config()?, 8);
    let task = tokio::spawn(runner.run());
    let response = router(controller.clone())
        .oneshot(request("GET", "/rusterisk/capabilities", Some("reader"))?)
        .await
        .unwrap_or_else(|never| match never {});
    controller.shutdown();
    task.await
        .map_err(|error| ControlError::Adapter(error.to_string()))??;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?
        .to_bytes();
    let capabilities: rusterisk_api::capabilities::Capabilities = serde_json::from_slice(&bytes)?;
    assert_eq!(capabilities.reference, rusterisk_api::REFERENCE_VERSION);
    assert_eq!(
        capabilities
            .operations
            .iter()
            .map(|op| op.operation.as_str())
            .collect::<Vec<_>>(),
        rusterisk_api::calls::CallOperation::ALL.map(|op| op.id())
    );
    assert!(capabilities.operations.iter().all(|op| !op.call_verified));
    let paths = capabilities.verified_call_paths;
    assert_eq!(
        paths
            .iter()
            .map(|path| path.path.as_str())
            .collect::<Vec<_>>(),
        [
            "registered_extensions",
            "incoming_sip_trunk",
            "outgoing_sip_trunk"
        ]
    );
    for path in paths {
        assert_eq!(path.signaling, "SIP over UDP");
        assert_eq!(path.media, "RTP");
        assert_eq!(path.codec, "PCMU");
        assert!(!path.conditions.is_empty());
    }
    Ok(())
}
