#[path = "support/time.rs"]
pub mod test_time;
use axum::{
    http::{HeaderMap, Method, StatusCode, Uri},
    routing::get,
    Router,
};
use serde_json::{json, Value};
use std::{
    io,
    process::{Output, Stdio},
};
use tokio::{net::TcpListener, process::Command};

mod support;

fn fixture(
    method: Method,
    uri: &Uri,
    headers: &HeaderMap,
    empty: bool,
) -> (StatusCode, &'static str) {
    let auth = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok());
    if method != Method::GET || auth != Some("Basic cmVhZGVyOnNhbXBsZQ==") {
        return (StatusCode::FORBIDDEN, "");
    }
    let body = match uri.path() {
        "/rusterisk/diagnostics/runtime" if !empty => {
            r#"{"version":"0.2.0","startup_time":"2026-11-21T04:25:00Z","control":{"turns":3,"late_turns":1,"drops":0},"signaling":{"turns":5,"late_turns":0,"drops":1},"media":{"turns":21,"late_turns":2,"drops":4}}"#
        }
        "/rusterisk/diagnostics/runtime" => {
            r#"{"version":"0.2.0","startup_time":"2026-11-21T04:25:00Z","control":{"turns":3,"late_turns":1,"drops":0},"signaling":{"turns":5,"late_turns":0,"drops":1},"media":{"turns":21,"late_turns":2,"drops":4},"call_slots":{"active":11,"awaiting_release":3,"limit":64,"capacity_refusals":7},"storage":{"active_recordings":0,"recording_limit":16,"available_recordings":16,"failed_recordings":1,"last_failure":"disk_full"}}"#
        }
        "/rusterisk/diagnostics/channels/leg-a" => {
            r#"{"id":"leg-a","generation":8,"creationtime":"t1","endpoint":"desk","state":"Up","held":true,"bridge_id":"mix"}"#
        }
        "/rusterisk/diagnostics/extensions/101/201" => {
            r#"{"from":"101","number":"201","disposition":"dial","application":"phone","destinations":[],"channels":["leg-a","leg-b"]}"#
        }
        "/rusterisk/diagnostics/channels" if !empty => {
            r#"[
            {"id":"leg-a","endpoint":"desk","state":"Up","creationtime":"t1","bridge_id":"mix","private":"omit-me"},
            {"id":"leg-b","endpoint":"102","state":"Up","creationtime":"t2","bridge_id":"mix"}
        ]"#
        }
        "/rusterisk/diagnostics/channels" | "/rusterisk/diagnostics/endpoints" => "[]",
        "/rusterisk/diagnostics/endpoints/static" => {
            r#"{"resource":"static","available":true,"registration":"absent","static_contact":true,"channel_ids":["leg-a"]}"#
        }
        "/rusterisk/diagnostics/endpoints/expired" => {
            r#"{"resource":"expired","available":false,"registration":"absent","static_contact":false,"channel_ids":[]}"#
        }
        "/rusterisk/diagnostics/endpoints/101" => {
            r#"{"resource":"101","available":true,"registration":"present","static_contact":false,"channel_ids":[]}"#
        }
        _ => return (StatusCode::NOT_FOUND, r#"{"message":"Endpoint not found"}"#),
    };
    (StatusCode::OK, body)
}

fn resources(empty: bool) -> Router {
    Router::new().fallback(get(
        move |method: Method, uri: Uri, headers: HeaderMap| async move {
            fixture(method, &uri, &headers, empty)
        },
    ))
}

async fn inspect(arguments: &[&str], empty: bool) -> io::Result<Output> {
    inspect_with(arguments, resources(empty)).await
}

async fn inspect_with(arguments: &[&str], router: Router) -> io::Result<Output> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let server = format!("http://{}", listener.local_addr()?);
    let mut process = Command::new(env!("CARGO_BIN_EXE_rusterisk-cli"));
    process
        .args(arguments)
        .args([
            "--server",
            &server,
            "--username",
            "reader",
            "--password-stdin",
        ])
        .kill_on_drop(true)
        .stdin(support::password_input(b"sample\n")?)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = process.spawn()?;
    tokio::select! {
        output = crate::test_time::Wait::Ready.bounded(child.wait_with_output()) => output?,
        result = axum::serve(listener,router) => Err(io::Error::other(format!("fixture stopped: {result:?}"))),
    }
}

async fn document(arguments: &[&str], empty: bool) -> io::Result<Value> {
    let output = inspect(arguments, empty).await?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[tokio::test]
async fn inspection_reports_routing_without_inferring_registration() -> io::Result<()> {
    let status = document(&["status", "--json"], true).await?;
    assert_eq!(status["version"], "0.2.0");
    assert_eq!(status["startup_time"], "2026-11-21T04:25:00Z");
    for command in ["endpoints", "channels"] {
        assert_eq!(document(&[command, "--json"], true).await?, json!([]));
    }
    for (endpoint, available, registered, fixed) in [
        ("static", true, "absent", true),
        ("expired", false, "absent", false),
        ("101", true, "present", false),
    ] {
        let value = document(&["endpoint", endpoint, "--json"], false).await?;
        assert_eq!(value["resource"], endpoint);
        assert_eq!(value["registration"], registered);
        assert_eq!(value["static_contact"], fixed);
        assert_eq!(value["available"], available);
    }
    let missing = inspect(&["endpoint", "missing", "--json"], false).await?;
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("404"));
    Ok(())
}

#[tokio::test]
async fn inspection_counts_legs_and_correlates_bridge_membership() -> io::Result<()> {
    let legs = document(&["channels", "--json"], false).await?;
    for (index, id) in [(0, "leg-a"), (1, "leg-b")] {
        assert_eq!(legs[index]["kind"], "call_leg");
        assert_eq!(legs[index]["id"], id);
        assert_eq!(legs[index]["bridge_ids"], serde_json::to_value(["mix"])?);
    }
    assert_eq!(legs[0]["endpoint"], "desk");
    assert!(!legs.to_string().contains("omit-me"));
    assert_eq!(
        document(&["channel", "leg-a", "--json"], false).await?,
        legs[0]
    );
    let text = inspect(&["channels"], false).await?;
    assert!(text.status.success());
    let lines = String::from_utf8_lossy(&text.stdout);
    assert!(lines
        .lines()
        .any(|line| line.contains("Call leg") && line.contains("leg-b") && line.contains("mix")));
    Ok(())
}

#[tokio::test]
async fn doctor_keeps_signaling_when_media_measurements_are_unavailable() -> io::Result<()> {
    let value = document(&["doctor", "channel", "leg-a", "--json"], false).await?;
    assert_eq!(value["state"], "Up");
    assert_eq!(value["held"], true);
    assert_eq!(value["traffic"]["observation"], "unavailable");
    assert_eq!(
        value["next_check"],
        "Resume the call on the phone and check both directions."
    );
    let route = document(&["doctor", "extension", "101", "201", "--json"], false).await?;
    assert_eq!(route["from"], "101");
    assert_eq!(route["number"], "201");
    assert!(route.get("steps").is_none());
    assert!(route["next_check"]
        .as_str()
        .is_some_and(|s| s.contains("event")));
    assert_eq!(route["application"], "phone");
    assert_eq!(route["channels"].as_array().map(Vec::len), Some(2));
    let terminal = inspect(&["doctor", "extension", "101", "201"], false).await?;
    assert!(terminal.status.success());
    let output = String::from_utf8_lossy(&terminal.stdout);
    assert!(output.contains("phone") && output.contains("leg-b"));
    Ok(())
}

#[tokio::test]
async fn either_packet_read_can_be_unavailable_while_authentication_errors_remain_fatal(
) -> io::Result<()> {
    for (first_succeeds, status) in [
        (false, StatusCode::SERVICE_UNAVAILABLE),
        (true, StatusCode::SERVICE_UNAVAILABLE),
        (false, StatusCode::UNAUTHORIZED),
        (true, StatusCode::FORBIDDEN),
    ] {
        let (first, _reader) = tokio::sync::watch::channel(first_succeeds);
        let app = resources(false).route("/rusterisk/channels/leg-a/rtp-statistics", get(move || {
            let available = first.send_replace(false);
            async move {
                if available {
                    (StatusCode::OK, r#"{"channel_id":"leg-a","creationtime":"t1","generation":8,"observed_at":"2026-11-21T10:00:00.000Z","local":{"source":"server_rtp","rxcount":2,"txcount":3}}"#)
                } else {
                    (status, "{}")
                }
            }
        }));
        let out = inspect_with(&["doctor", "channel", "leg-a", "--json"], app).await?;
        if status == StatusCode::SERVICE_UNAVAILABLE {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let value: Value = serde_json::from_slice(&out.stdout)?;
            assert_eq!(value["state"], "Up");
            assert_eq!(value["held"], true);
            assert_eq!(value["endpoint"], "desk");
            assert_eq!(value["traffic"]["observation"], "unavailable");
            assert!(value["traffic"]["received"].is_null());
            assert!(value["traffic"]["sent"].is_null());
        } else {
            assert!(!out.status.success());
            assert!(out.stdout.is_empty());
            assert!(String::from_utf8_lossy(&out.stderr).contains(status.as_str()));
        }
    }
    Ok(())
}

#[tokio::test]
async fn runtime_diagnosis_shows_each_processing_loop() -> io::Result<()> {
    let report = document(&["doctor", "runtime", "--json"], true).await?;
    assert_eq!(report["media"]["late_turns"], 2);
    assert_eq!(report["call_slots"]["capacity_refusals"], 7);
    let output = inspect(&["doctor", "runtime"], true).await?;
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).map_err(io::Error::other)?;
    assert!(text.contains("media") && text.contains("21") && text.contains("drops"));
    assert!(
        text.contains("11 active")
            && text.contains("3 awaiting release")
            && text.contains("limit 64")
            && text.contains("7 capacity refusals")
    );
    let previous = document(&["doctor", "runtime", "--json"], false).await?;
    assert!(previous.get("call_slots").is_none());
    Ok(())
}

#[tokio::test]
async fn storage_diagnosis_distinguishes_unreported_slots_and_reports_recording_failures(
) -> io::Result<()> {
    let command = ["doctor", "storage", "--json"];
    assert!(document(&command, false).await?.is_null());
    let observed = document(&command, true).await?;
    assert_eq!(observed["active_recordings"], 0);
    assert_eq!(
        observed["available_recordings"],
        observed["recording_limit"]
    );
    assert_eq!(observed["last_failure"], "disk_full");
    let display = inspect(&["doctor", "storage"], true).await?;
    assert!(display.status.success());
    assert!(String::from_utf8_lossy(&display.stdout).contains("disk_full"));
    Ok(())
}
