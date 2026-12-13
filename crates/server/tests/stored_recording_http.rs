use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
};
use base64::Engine;
use http_body_util::BodyExt;
use rusterisk_api::ChannelId;
use rusterisk_config::Config;
use rusterisk_media::Frame;
use rusterisk_server::{http::router, storage::StorageWorker, ControlError, Controller};
use tower::ServiceExt;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}
fn request(method: &str, path: &str, user: &str) -> Result<Request<Body>, ControlError> {
    Request::builder()
        .method(method)
        .uri(path)
        .header(
            "Authorization",
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:password"))
            ),
        )
        .body(Body::empty())
        .map_err(failure)
}
async fn json<T: serde::de::DeserializeOwned>(response: Response) -> Result<T, ControlError> {
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(failure)?
        .to_bytes();
    Ok(serde_json::from_slice(&bytes)?)
}

#[tokio::test]
async fn stored_recording_routes_require_authentication_and_protect_writes_from_read_only_users(
) -> Result<(), ControlError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let mut saved = storage
        .record(ChannelId::try_from("saved".to_owned())?, 8000)
        .await
        .map_err(failure)?;
    for _ in 0..100 {
        saved
            .try_write(Frame::new(&[1234; 160], 8000).map_err(failure)?)
            .map_err(failure)?;
        storage.recordings().await.map_err(failure)?;
    }
    saved.finish().await.map_err(failure)?;
    let pending = storage
        .record(ChannelId::try_from("pending".to_owned())?, 8000)
        .await
        .map_err(failure)?;
    let mut config = Config::from_toml(
        r#"
[extensions.101]
password = "phone-pass"
[management]
username = "app"
password = "password"
"#,
    )
    .map_err(failure)?;
    let mut reader = config.users[0].clone();
    reader.name = "reader".into();
    reader.read_only = true;
    config.users.push(reader);
    let (controller, runner, _effects) = Controller::new(config, 4);
    let runner = tokio::spawn(runner.with_storage(storage.clone())?.run());
    let result = async {
        let app = router(controller.clone());
        let expected =
            std::fs::read(directory.path().join("recordings/saved.wav")).map_err(failure)?;
        let archive = "/rusterisk/recordings/saved/archive";
        for path in [archive, "/rusterisk/call-history"] {
            assert_eq!(
                app.clone()
                    .oneshot(request("GET", path, "invalid")?)
                    .await
                    .map_err(failure)?
                    .status(),
                StatusCode::UNAUTHORIZED
            );
        }
        let archive_response = app
            .clone()
            .oneshot(request("GET", archive, "reader")?)
            .await
            .map_err(failure)?;
        assert_eq!(archive_response.status(), StatusCode::OK);
        assert_eq!(
            archive_response
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(archive_response.headers()["content-type"], "audio/wav");
        assert_eq!(
            archive_response.headers()["content-length"],
            expected.len().to_string()
        );
        let tag = archive_response.headers()["etag"].clone();
        assert_eq!(
            archive_response
                .into_body()
                .collect()
                .await
                .map_err(failure)?
                .to_bytes()
                .as_ref(),
            expected
        );
        let mut readonly = request("DELETE", archive, "reader")?;
        readonly.headers_mut().insert("if-match", tag);
        assert_eq!(
            app.clone()
                .oneshot(readonly)
                .await
                .map_err(failure)?
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            app.clone()
                .oneshot(request("DELETE", archive, "app")?)
                .await
                .map_err(failure)?
                .status(),
            StatusCode::PRECONDITION_REQUIRED
        );
        let mut stale = request("DELETE", archive, "app")?;
        stale.headers_mut().insert(
            "if-match",
            axum::http::HeaderValue::from_static("\"wrong\""),
        );
        assert_eq!(
            app.clone().oneshot(stale).await.map_err(failure)?.status(),
            StatusCode::PRECONDITION_FAILED
        );
        storage
            .start_call(
                ChannelId::try_from("observed".to_owned())?,
                "2026-12-05T00:00:00Z",
            )
            .await
            .map_err(failure)?;
        let history = app
            .clone()
            .oneshot(request("GET", "/rusterisk/call-history?limit=1", "reader")?)
            .await
            .map_err(failure)?;
        assert_eq!(history.status(), StatusCode::OK);
        assert_eq!(
            history
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            json::<rusterisk_api::history::CallHistoryPage>(history)
                .await?
                .records[0]
                .id,
            "observed"
        );
        assert!(storage
            .record(ChannelId::try_from("pending".to_owned())?, 8000)
            .await
            .is_err());
        let runtime = app
            .clone()
            .oneshot(request("GET", "/rusterisk/diagnostics/runtime", "reader")?)
            .await
            .map_err(failure)?;
        let observation = json::<rusterisk_api::diagnosis::RuntimeObservation>(runtime)
            .await?
            .storage
            .ok_or(ControlError::Invalid("Missing storage observation"))?;
        assert_eq!(observation.active_recordings, 1);
        assert_eq!(observation.failed_recordings, 1);
        assert_eq!(
            observation.last_failure,
            Some(rusterisk_api::diagnosis::RecordingFailure::Conflict)
        );
        assert_eq!(
            observation.available_recordings + 1,
            observation.recording_limit
        );
        let mut held = Vec::new();
        for _ in 0..16 {
            let response = app
                .clone()
                .oneshot(request("GET", archive, "reader")?)
                .await
                .map_err(failure)?;
            assert_eq!(response.status(), StatusCode::OK);
            held.push(response);
        }
        assert_eq!(
            app.clone()
                .oneshot(request("GET", archive, "reader")?)
                .await
                .map_err(failure)?
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(held.pop());
        let replacement = app
            .clone()
            .oneshot(request("GET", archive, "reader")?)
            .await
            .map_err(failure)?;
        assert_eq!(replacement.status(), StatusCode::OK);
        drop(replacement);
        drop(held);
        let publication = app
            .clone()
            .oneshot(request("GET", archive, "reader")?)
            .await
            .map_err(failure)?;
        let mut release = request("DELETE", archive, "app")?;
        release
            .headers_mut()
            .insert("if-match", publication.headers()["etag"].clone());
        drop(publication);
        assert_eq!(
            app.clone()
                .oneshot(release)
                .await
                .map_err(failure)?
                .status(),
            StatusCode::NO_CONTENT
        );
        assert!(!directory
            .path()
            .join("recordings/saved.wav")
            .try_exists()
            .map_err(failure)?);
        assert_eq!(
            app.oneshot(request("GET", archive, "app")?)
                .await
                .map_err(failure)?
                .status(),
            StatusCode::NOT_FOUND
        );
        assert!(directory.path().join("recordings/pending.partial").exists());
        Ok(())
    }
    .await;
    pending.cancel().await.map_err(failure)?;
    controller.shutdown();
    runner.await.map_err(failure)??;
    worker.close().await.map_err(failure)?;
    result
}
