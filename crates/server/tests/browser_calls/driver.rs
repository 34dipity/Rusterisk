use super::{failure, recording, resources, runtime_inputs};
use futures_util::StreamExt;
use rusterisk_server::ControlError;
use rusterisk_test_support::Wait;
use std::{
    io::Write,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};
use tokio_tungstenite::{tungstenite::client::IntoClientRequest, MaybeTlsStream, WebSocketStream};
type Events = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

const MAX_RECORDING_BYTES: usize = 1024 * 1024;
const RECORDING_NAME: &str = "browser-known";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BrowserBackend {
    Rusterisk,
    PackagedRusterisk,
    Asterisk,
    PackagedAsterisk,
}

impl BrowserBackend {
    pub(super) fn select(value: Option<&str>) -> Result<Self, ControlError> {
        match value {
            None | Some("rusterisk") => Ok(Self::Rusterisk),
            Some("packaged-rusterisk") => Ok(Self::PackagedRusterisk),
            Some("asterisk") => Ok(Self::Asterisk),
            Some("packaged-asterisk") => Ok(Self::PackagedAsterisk),
            Some(_) => Err(failure("unknown browser call fixture")),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Rusterisk | Self::PackagedRusterisk => "rusterisk",
            Self::Asterisk | Self::PackagedAsterisk => "asterisk",
        }
    }

    pub(super) fn ui_bind(self) -> SocketAddr {
        let port = match self {
            Self::Rusterisk | Self::Asterisk => 0,
            Self::PackagedRusterisk | Self::PackagedAsterisk => 3000,
        };
        SocketAddr::from((Ipv4Addr::LOCALHOST, port))
    }

    pub(super) fn external_server(self) -> Option<SocketAddr> {
        match self {
            Self::Rusterisk => None,
            Self::PackagedRusterisk | Self::Asterisk | Self::PackagedAsterisk => {
                Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 8088)))
            }
        }
    }
}

async fn reference_events(address: SocketAddr) -> Result<Events, ControlError> {
    let mut request = format!("ws://{address}/ari/events?app=calls")
        .into_client_request()
        .map_err(failure)?;
    request.headers_mut().insert(
        "Authorization",
        "Basic YXBwOnRlc3QtcGFzc3dvcmQ=".parse().map_err(failure)?,
    );
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", "ari".parse().map_err(failure)?);
    let (socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(failure)?;
    Ok(socket)
}

pub(super) fn combine(
    operation: Result<(), ControlError>,
    cleanup: Result<(), ControlError>,
) -> Result<(), ControlError> {
    match (operation, cleanup) {
        (operation, Ok(())) => operation,
        (Ok(()), Err(error)) => Err(error),
        (Err(operation), Err(cleanup)) => Err(failure(format!(
            "{operation}; browser fixture cleanup failed: {cleanup}"
        ))),
    }
}

pub(super) async fn download_recording(
    backend: BrowserBackend,
    address: SocketAddr,
    destination: &Path,
) -> Result<(), ControlError> {
    let (path, user, password) = match backend {
        BrowserBackend::Rusterisk | BrowserBackend::PackagedRusterisk => (
            format!("/rusterisk/recordings/{RECORDING_NAME}/archive"),
            "archive",
            "archive-pass",
        ),
        BrowserBackend::Asterisk | BrowserBackend::PackagedAsterisk => (
            format!("/ari/recordings/stored/{RECORDING_NAME}/file"),
            "app",
            "test-password",
        ),
    };
    let mut response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Wait::Scenario.duration())
        .build()
        .map_err(failure)?
        .get(format!("http://{address}{path}"))
        .basic_auth(user, Some(password))
        .send()
        .await
        .map_err(failure)?
        .error_for_status()
        .map_err(failure)?;
    let mut audio = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failure)? {
        if chunk.len() > MAX_RECORDING_BYTES - audio.len() {
            return Err(ControlError::Capacity);
        }
        audio.extend_from_slice(&chunk);
    }
    std::fs::create_dir_all(
        destination
            .parent()
            .ok_or(ControlError::Invalid("Missing recording directory"))?,
    )
    .map_err(failure)?;
    let mut file = std::fs::File::create_new(destination).map_err(failure)?;
    let written = file.write_all(&audio).and_then(|()| file.flush());
    drop(file);
    let checked = written
        .map_err(failure)
        .and_then(|()| recording(destination));
    match checked {
        Ok(()) => Ok(()),
        Err(error) => combine(
            Err(error),
            std::fs::remove_file(destination).map_err(failure),
        ),
    }
}

pub(super) fn recording_complete(event: &serde_json::Value) -> Result<bool, ControlError> {
    let recording = &event["recording"];
    if recording["name"] != RECORDING_NAME {
        return Ok(false);
    }
    match event["type"].as_str() {
        Some("RecordingFinished")
            if recording["state"] == "done" && recording["format"] == "wav" =>
        {
            Ok(true)
        }
        Some("RecordingFailed" | "RecordingFinished") => {
            Err(failure("reference recording did not finish"))
        }
        _ => Ok(false),
    }
}

async fn reference_message(events: &mut Option<Events>) -> Result<bool, ControlError> {
    let Some(socket) = events else {
        return std::future::pending().await;
    };
    let message = socket
        .next()
        .await
        .ok_or(ControlError::ServiceClosed)?
        .map_err(failure)?;
    if message.is_close() {
        return Err(ControlError::ServiceClosed);
    }
    if !message.is_text() {
        return Ok(false);
    }
    recording_complete(&serde_json::from_slice(&message.into_data())?)
}

pub(super) struct BrowserRun<'a> {
    pub directory: &'a Path,
    pub ui: SocketAddr,
    pub server: SocketAddr,
    pub backend: BrowserBackend,
    pub alice: &'a Path,
    pub bob: &'a Path,
    pub recording: &'a Path,
}

impl BrowserRun<'_> {
    pub async fn run(self) -> Result<(), ControlError> {
        let mut subscription = match self.backend {
            BrowserBackend::Rusterisk | BrowserBackend::PackagedRusterisk => None,
            BrowserBackend::Asterisk | BrowserBackend::PackagedAsterisk => Some(
                Wait::Ready
                    .bounded(reference_events(self.server))
                    .await
                    .map_err(failure)??,
            ),
        };
        let operation = self.run_subscribed(&mut subscription).await;
        match subscription {
            Some(mut socket) => combine(
                operation,
                Wait::Shutdown
                    .bounded(socket.close(None))
                    .await
                    .map_err(failure)
                    .and_then(|result| result.map_err(failure)),
            ),
            None => operation,
        }
    }

    async fn run_subscribed(&self, subscription: &mut Option<Events>) -> Result<(), ControlError> {
        let api = if subscription.is_some() { "ari/" } else { "" };
        let mut child = tokio::process::Command::new("node")
            .current_dir(self.directory)
            .args([
                "--max-old-space-size=256",
                "node_modules/@playwright/test/cli.js",
                "test",
            ])
            .env("RUSTERISK_BROWSER_UI", format!("http://{}", self.ui))
            .env("RUSTERISK_BROWSER_SERVER", self.backend.name())
            .env(
                "RUSTERISK_BROWSER_API",
                format!("http://{}/{api}", self.server),
            )
            .env(
                "RUSTERISK_BROWSER_SIGNALING",
                format!("ws://{}/ws", self.server),
            )
            .env("RUSTERISK_BROWSER_ALICE_AUDIO", self.alice)
            .env("RUSTERISK_BROWSER_BOB_AUDIO", self.bob)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(failure)?;
        let operation = rusterisk_test_support::Wait::Browser
            .bounded(async {
                let mut events = 0;
                let mut browser_done = false;
                let mut recording_done = subscription.is_none();
                while !(browser_done && recording_done) {
                    tokio::select! {
                        status = child.wait(), if !browser_done => {
                            let status = status.map_err(failure)?;
                            if !status.success() {
                                return Err(failure(format!("browser fixture failed: {status}")));
                            }
                            browser_done = true;
                        }
                        event = reference_message(subscription), if !recording_done => {
                            recording_done = event?;
                            events += 1;
                            if events > 512 {
                                return Err(ControlError::Capacity);
                            }
                        }
                    }
                }
                Ok(())
            })
            .await
            .map_err(failure)
            .and_then(|result| result);
        if let Err(primary) = operation {
            eprintln!(
                "browser resource counters: {}",
                resources::snapshot(Path::new("/sys/fs/cgroup"))
            );
            if child.id().is_some() {
                if let Err(cleanup) = child.kill().await {
                    return Err(failure(format!(
                        "{primary}; child cleanup failed: {cleanup}"
                    )));
                }
            }
            return Err(primary);
        }
        download_recording(self.backend, self.server, self.recording).await?;
        if let Some(artifacts) = std::env::var_os("RUSTERISK_BROWSER_ARTIFACTS") {
            runtime_inputs::RuntimeInputs::new(
                self.ui,
                self.server,
                self.alice,
                self.bob,
                self.recording,
            )
            .and_then(|inputs| inputs.save(&PathBuf::from(artifacts).join("runtime")))
            .map_err(failure)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod selection_tests {
    use super::BrowserBackend;
    use rusterisk_server::ControlError;
    use std::net::{Ipv4Addr, SocketAddr};

    #[test]
    fn packaged_rusterisk_joins_the_owned_server_with_an_exact_browser_origin(
    ) -> Result<(), ControlError> {
        for (selected, ui_port, server_port, route) in [
            (None, 0, None, "rusterisk"),
            (Some("rusterisk"), 0, None, "rusterisk"),
            (Some("asterisk"), 0, Some(8088), "asterisk"),
            (Some("packaged-rusterisk"), 3000, Some(8088), "rusterisk"),
            (Some("packaged-asterisk"), 3000, Some(8088), "asterisk"),
        ] {
            let backend = BrowserBackend::select(selected)?;
            assert_eq!(
                backend.ui_bind(),
                SocketAddr::from((Ipv4Addr::LOCALHOST, ui_port)),
                "{selected:?}"
            );
            assert_eq!(
                backend.external_server(),
                server_port.map(|port| SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
                "{selected:?}"
            );
            assert_eq!(backend.name(), route, "{selected:?}");
        }
        assert!(BrowserBackend::select(Some("external")).is_err());
        Ok(())
    }
}
