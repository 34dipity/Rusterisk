use axum::{body::Body, http::Request, Router};
use http_body_util::BodyExt;
use rusterisk_api::ChannelId;
use rusterisk_config::Config;
use rusterisk_server::{
    http::router, ControlError, Controller, IncomingCall, IncomingTarget, Signal,
};
use rusterisk_test_support::Wait;
use serde_json::Value;
use tower::ServiceExt;

fn fail(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

async fn read(app: &Router, path: &str) -> Result<Value, ControlError> {
    let req = Request::builder()
        .uri(path)
        .header("Authorization", "Basic cmVhZGVyOnBhc3N3b3Jk")
        .body(Body::empty())
        .map_err(fail)?;
    let response = app
        .clone()
        .oneshot(req)
        .await
        .unwrap_or_else(|never| match never {});
    assert_eq!(response.status().as_u16(), 200, "{path}");
    Ok(serde_json::from_slice(
        &response
            .into_body()
            .collect()
            .await
            .map_err(fail)?
            .to_bytes(),
    )?)
}

async fn read_after_signal(
    app: &Router,
    path: &str,
    applied: impl Fn(&Value) -> bool,
) -> Result<Value, ControlError> {
    Wait::Ready
        .bounded(async {
            loop {
                let observed = read(app, path).await?;
                if applied(&observed) {
                    return Ok(observed);
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| ControlError::Adapter(format!("Signal did not reach {path}")))?
}

#[tokio::test]
async fn read_only_diagnosis_matches_the_authenticated_source_and_the_live_call(
) -> Result<(), ControlError> {
    let config = Config::from_toml(
        r#"
[management]
username = "reader"
password = "password"
read_only = true
[extensions.101]
password = "phone-pass"
[extensions.102]
password = "local-pass"
[groups.600]
members = ["101", "102"]
[trunks.line]
username = "line"
password = "trunk-pass"
contact = "sip:gateway@127.0.0.1:5080"
[applications.reception]
password = "app-pass"
destinations = ["101", "102"]
[[routes]]
from = ["line"]
number = "5550100"
application = "reception"
destination = "600"
"#,
    )
    .map_err(fail)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let task = tokio::spawn(runner.run());
    let result = async {
        let app = router(controller.clone());
        let path = "/rusterisk/diagnostics/runtime";
        let request = Request::builder()
            .uri(path)
            .body(Body::empty())
            .map_err(fail)?;
        let denied = app
            .clone()
            .oneshot(request)
            .await
            .unwrap_or_else(|never| match never {});
        assert_eq!(denied.status().as_u16(), 401);
        let first = read(&app, path).await?;
        let second = read(&app, path).await?;
        assert_eq!(
            second["call_slots"],
            serde_json::json!({"active":0,"awaiting_release":0,"limit":8,"capacity_refusals":0})
        );
        assert!(second["control"]["turns"].as_u64() > first["control"]["turns"].as_u64());
        for name in ["control", "signaling", "media"] {
            for counter in ["turns", "late_turns", "drops"] {
                assert!(second[name][counter].is_u64());
            }
        }
        let key = controller
            .incoming(IncomingCall {
                id: ChannelId::try_from("first-leg".to_owned())?,
                endpoint: "line".into(),
                caller: "101".into(),
                context: "101".into(),
                extension: "5550100".into(),
                target: IncomingTarget::Dialplan,
            })
            .await?;
        let route = read(&app, "/rusterisk/diagnostics/extensions/line/5550100").await?;
        assert_eq!(route["from"], "line");
        assert_eq!(route["number"], "5550100");
        assert_eq!(route["application"], "reception");
        assert_eq!(route["disposition"], "dial");
        assert_eq!(route["destinations"][0]["endpoint"], "101");
        assert_eq!(route["destinations"][1]["endpoint"], "102");
        assert_eq!(route["channels"].as_array().map(Vec::len), Some(3));
        assert!(route.get("steps").is_none());
        let other = read(&app, "/rusterisk/diagnostics/extensions/101/5550100").await?;
        assert_eq!(other["disposition"], "missing");
        assert_eq!(other["channels"], serde_json::json!([]));
        controller
            .signal(Signal::PeerDirection {
                key,
                direction: rusterisk_core::PeerMediaDirection::SendOnly,
            })
            .await?;
        let remote_hold = read_after_signal(
            &app,
            "/rusterisk/diagnostics/channels/first-leg",
            |channel| channel["hold_source"] == "peer",
        )
        .await?;
        assert_eq!(remote_hold["held"], true);
        assert_eq!(remote_hold["hold_source"], "peer");
        Ok(())
    }
    .await;
    controller.shutdown();
    task.await.map_err(fail)??;
    result
}
