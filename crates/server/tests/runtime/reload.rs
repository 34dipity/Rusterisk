use base64::Engine;
use http_body_util::{BodyExt, Empty};
use hyper::header::HeaderValue;
use hyper::{body::Bytes, client::conn::http1::SendRequest, Request};
use hyper_util::rt::TokioIo;
use reqwest::{Client, StatusCode};
use rusterisk_client::{CallEvent, CallEvents, CallState};
use rusterisk_config::Config;
use rusterisk_server::{runtime::Server, ControlError, Controller};
use rusterisk_test_support::Wait;
use std::{net::SocketAddr, path::Path};
use tokio::{net::TcpStream, task::JoinHandle};

#[derive(Clone, Copy)]
struct Access {
    password: &'static str,
    origin: &'static str,
}

const OLD: Access = Access {
    password: "test-password",
    origin: "https://old.example",
};
const REPLACEMENT: Access = Access {
    password: "replacement-password",
    origin: "https://replacement.example",
};

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn verify(condition: bool, reason: &'static str) -> Result<(), ControlError> {
    condition.then_some(()).ok_or(ControlError::Invalid(reason))
}

fn combine<T>(
    primary: Result<T, ControlError>,
    cleanup: Result<(), ControlError>,
) -> Result<T, ControlError> {
    match (primary, cleanup) {
        (primary, Ok(())) => primary,
        (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(cleanup)) => Err(failure(format!(
            "{primary}; runtime reload cleanup failed: {cleanup}"
        ))),
    }
}

async fn joined(mut task: JoinHandle<Result<(), ControlError>>) -> Result<(), ControlError> {
    match Wait::Shutdown.bounded(&mut task).await {
        Ok(result) => result.map_err(failure)?,
        Err(primary) => {
            task.abort();
            let result = Err(failure(primary));
            match task.await {
                Err(error) if error.is_cancelled() => result,
                Err(error) => combine(result, Err(failure(error))),
                Ok(cleanup) => combine(result, cleanup),
            }
        }
    }
}

fn configuration(access: Access) -> Result<Config, ControlError> {
    Config::from_toml(&format!(
        r#"
sip = "127.0.0.1:0"
http = "127.0.0.1:0"
origins = ["{}"]
[management]
username = "app"
password = "{}"
[extensions.101]
password = "phone-a"
[extensions.102]
password = "phone-b"
[applications.reception]
password = "desk-password"
destinations = ["102"]
[[routes]]
from = ["101"]
number = "700"
application = "reception"
destination = "102"
"#,
        access.origin, access.password
    ))
    .map_err(ControlError::Configuration)
}

fn authorization(access: Access) -> Result<HeaderValue, ControlError> {
    let encoded =
        base64::engine::general_purpose::STANDARD.encode(format!("app:{}", access.password));
    let mut value = HeaderValue::from_str(&format!("Basic {encoded}")).map_err(failure)?;
    value.set_sensitive(true);
    Ok(value)
}

struct KeepAlive {
    address: SocketAddr,
    sender: SendRequest<Empty<Bytes>>,
    connection: JoinHandle<Result<(), ControlError>>,
}

impl KeepAlive {
    async fn connect(address: SocketAddr) -> Result<Self, ControlError> {
        let (sender, connection) = Wait::Ready
            .bounded(async {
                let stream = TcpStream::connect(address).await.map_err(failure)?;
                hyper::client::conn::http1::handshake(TokioIo::new(stream))
                    .await
                    .map_err(failure)
            })
            .await
            .map_err(failure)??;
        Ok(Self {
            address,
            sender,
            connection: tokio::spawn(async move { connection.await.map_err(failure) }),
        })
    }

    async fn runtime(&mut self, access: Access) -> Result<StatusCode, ControlError> {
        Wait::Ready
            .bounded(async {
                let request = Request::builder()
                    .uri("/rusterisk/diagnostics/runtime")
                    .header("Host", self.address.to_string())
                    .header("Origin", access.origin)
                    .header("Authorization", authorization(access)?)
                    .body(Empty::new())
                    .map_err(failure)?;
                let response = self.sender.send_request(request).await.map_err(failure)?;
                let status = response.status();
                let mut body = response.into_body();
                let mut size = 0usize;
                while let Some(frame) = body.frame().await {
                    if let Some(data) = frame.map_err(failure)?.data_ref() {
                        size = size.checked_add(data.len()).ok_or(ControlError::Capacity)?;
                        if size > 16_384 {
                            return Err(ControlError::Capacity);
                        }
                    }
                }
                Ok(status)
            })
            .await
            .map_err(failure)?
    }

    async fn close(self) -> Result<(), ControlError> {
        let Self {
            sender, connection, ..
        } = self;
        drop(sender);
        joined(connection).await
    }
}

async fn body(mut response: reqwest::Response) -> Result<Vec<u8>, ControlError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failure)? {
        let size = bytes
            .len()
            .checked_add(chunk.len())
            .ok_or(ControlError::Capacity)?;
        if size > 16_384 {
            return Err(ControlError::Capacity);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

struct Fixture {
    initial: Config,
    address: SocketAddr,
    sip: SocketAddr,
    controller: Controller,
    server: JoinHandle<Result<(), ControlError>>,
    http: Client,
    desk: rusterisk_client::Client,
    keepalive: Option<KeepAlive>,
}

impl Fixture {
    async fn start(data: &Path) -> Result<Self, ControlError> {
        let http = Client::builder()
            .no_proxy()
            .http1_only()
            .timeout(Wait::Io.duration())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(failure)?;
        let initial = configuration(OLD)?;
        let server = Server::bind(initial.clone(), 4, data.to_owned()).await?;
        let locations = server.local_addr().and_then(|address| {
            let listeners = server.sip_listeners()?;
            let [(name, sip)] = listeners.as_slice() else {
                return Err(ControlError::Invalid("Expected one SIP listener"));
            };
            verify(name == "udp", "SIP listener identity changed")?;
            let desk = rusterisk_client::Client::new(
                &format!("http://{address}"),
                "reception",
                "desk-password",
            )
            .map_err(failure)?;
            Ok((address, *sip, desk))
        });
        let controller = server.controller();
        let task = tokio::spawn(server.run());
        let (address, sip, desk) = match locations {
            Ok(locations) => locations,
            Err(error) => {
                controller.shutdown();
                return combine(Err(error), joined(task).await);
            }
        };
        Ok(Self {
            initial,
            address,
            sip,
            controller,
            server: task,
            http,
            desk,
            keepalive: None,
        })
    }

    async fn runtime(&self, access: Access) -> Result<StatusCode, ControlError> {
        let response = self
            .http
            .get(format!(
                "http://{}/rusterisk/diagnostics/runtime",
                self.address
            ))
            .basic_auth("app", Some(access.password))
            .header("Origin", access.origin)
            .send()
            .await
            .map_err(failure)?;
        let status = response.status();
        body(response).await?;
        Ok(status)
    }

    async fn check_access(
        &mut self,
        access: Access,
        expected: StatusCode,
    ) -> Result<(), ControlError> {
        let actual = self.runtime(access).await?;
        if actual != expected {
            return Err(failure(format!(
                "HTTP access returned {actual} instead of {expected}"
            )));
        }
        let actual = self
            .keepalive
            .as_mut()
            .ok_or(ControlError::Capacity)?
            .runtime(access)
            .await?;
        if actual != expected {
            return Err(failure(format!(
                "Established HTTP access returned {actual} instead of {expected}"
            )));
        }
        Ok(())
    }

    async fn stream(&self) -> Result<CallEvents, ControlError> {
        let mut events = self.desk.events().await.map_err(failure)?;
        assert_eq!(
            events.next().await.map_err(failure)?,
            Some(CallEvent::Snapshot { calls: Vec::new() })
        );
        Ok(events)
    }

    async fn receive_call(&self, events: &mut CallEvents, id: &str) -> Result<(), ControlError> {
        self.controller
            .incoming(rusterisk_server::IncomingCall {
                id: id.to_owned().try_into()?,
                endpoint: "101".into(),
                caller: "101".into(),
                context: "101".into(),
                extension: "700".into(),
                target: rusterisk_server::IncomingTarget::Dialplan,
            })
            .await?;
        let Some(CallEvent::Incoming { call }) = events.next().await.map_err(failure)? else {
            return Err(ControlError::Invalid("Expected a delegated call"));
        };
        assert_eq!(call.state, CallState::AwaitingDestination);
        self.desk.end_call(&call.id).await.map_err(failure)?;
        assert!(
            matches!(events.next().await.map_err(failure)?,Some(CallEvent::Updated{call:ended}) if ended.id==call.id && ended.state==CallState::Ended)
        );
        Ok(())
    }

    async fn sip_options(&self, identity: &str) -> Result<(), ControlError> {
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0")
            .await
            .map_err(failure)?;
        let local = socket.local_addr().map_err(failure)?;
        let result = Wait::Ready.bounded(async {
            let packet = format!("OPTIONS sip:probe@{} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bK-reload-{identity}\r\nFrom: <sip:probe@localhost>;tag=probe\r\nTo: <sip:probe@localhost>\r\nCall-ID: reload-{identity}\r\nCSeq: 1 OPTIONS\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n", self.sip);
            let sent = socket.send_to(packet.as_bytes(), self.sip).await.map_err(failure)?;
            verify(sent == packet.len(), "Incomplete SIP probe")?;
            let mut bytes = [0; 16_385];
            let (size, peer) = socket.recv_from(&mut bytes).await.map_err(failure)?;
            let response = std::str::from_utf8(&bytes[..size]).map_err(failure)?;
            verify(peer == self.sip && response.starts_with("SIP/2.0 200 ")
                && response.contains(&format!("Call-ID: reload-{identity}\r\n")), "Original SIP listener stopped responding")
        }).await.map_err(failure).and_then(|result| result);
        drop(socket);
        combine(
            result,
            std::net::UdpSocket::bind(local).map(drop).map_err(failure),
        )
    }

    async fn finish(
        self,
        primary: Result<(), ControlError>,
        data: &Path,
    ) -> Result<(), ControlError> {
        let Self {
            controller,
            server,
            http,
            desk,
            keepalive,
            address,
            sip,
            ..
        } = self;
        let mut result = primary;
        drop(desk);
        if let Some(keepalive) = keepalive {
            result = combine(result, keepalive.close().await);
        }
        drop(http);
        controller.shutdown();
        result = combine(result, joined(server).await);
        for release in [
            std::net::TcpListener::bind(address)
                .map(drop)
                .map_err(failure),
            std::net::UdpSocket::bind(sip).map(drop).map_err(failure),
            rusterisk_storage::Store::open(data)
                .map(drop)
                .map_err(failure),
        ] {
            result = combine(result, release);
        }
        result
    }
}

async fn publish(fixture: &mut Fixture) -> Result<(), ControlError> {
    verify(
        fixture.initial.http.bind.port() == 0
            && fixture
                .initial
                .transports
                .first()
                .is_some_and(|transport| transport.bind.port() == 0),
        "The fixture lost requested ephemeral listener settings",
    )?;
    fixture.keepalive = Some(KeepAlive::connect(fixture.address).await?);
    fixture.check_access(OLD, StatusCode::OK).await?;
    let mut events = fixture.stream().await?;
    fixture.receive_call(&mut events, "before-reload").await?;
    fixture.sip_options("before-publication").await?;
    let replacement = configuration(REPLACEMENT)?;
    fixture.controller.reload(replacement).await?;
    let old_password = Access {
        password: OLD.password,
        origin: REPLACEMENT.origin,
    };
    let old_origin = Access {
        password: REPLACEMENT.password,
        origin: OLD.origin,
    };
    for (access, expected) in [
        (old_password, StatusCode::UNAUTHORIZED),
        (old_origin, StatusCode::FORBIDDEN),
        (REPLACEMENT, StatusCode::OK),
    ] {
        fixture.check_access(access, expected).await?;
    }
    fixture.receive_call(&mut events, "after-reload").await?;
    fixture.sip_options("after-publication").await
}

async fn reject(fixture: &mut Fixture) -> Result<(), ControlError> {
    fixture.keepalive = Some(KeepAlive::connect(fixture.address).await?);
    let mut events = fixture.stream().await?;
    let mut invalid = configuration(REPLACEMENT)?;
    invalid.endpoints[0].codecs.clear();
    let mut changed_http = configuration(REPLACEMENT)?;
    changed_http
        .http
        .bind
        .set_ip("127.0.0.2".parse().map_err(failure)?);
    let mut changed_sip = configuration(REPLACEMENT)?;
    changed_sip
        .transports
        .first_mut()
        .ok_or(ControlError::Capacity)?
        .bind
        .set_ip("127.0.0.2".parse().map_err(failure)?);
    for (replacement, channel) in [
        (invalid, "no-codecs"),
        (changed_http, "changed-http"),
        (changed_sip, "changed-sip"),
    ] {
        verify(
            fixture.controller.reload(replacement).await.is_err(),
            "Invalid replacement was published",
        )?;
        for (access, expected) in [
            (OLD, StatusCode::OK),
            (
                Access {
                    password: REPLACEMENT.password,
                    origin: OLD.origin,
                },
                StatusCode::UNAUTHORIZED,
            ),
            (
                Access {
                    password: OLD.password,
                    origin: REPLACEMENT.origin,
                },
                StatusCode::FORBIDDEN,
            ),
        ] {
            fixture.check_access(access, expected).await?;
        }
        fixture.receive_call(&mut events, channel).await?;
        fixture.sip_options(channel).await?;
    }
    Ok(())
}

enum Scenario {
    Publication,
    Rejection,
}

async fn run(data: &Path, scenario: Scenario) -> Result<(), ControlError> {
    let mut fixture = Fixture::start(data).await?;
    let result = Wait::Shutdown
        .bounded(async {
            match scenario {
                Scenario::Publication => publish(&mut fixture).await,
                Scenario::Rejection => reject(&mut fixture).await,
            }
        })
        .await
        .map_err(failure)
        .and_then(|result| result);
    fixture.finish(result, data).await
}

#[tokio::test]
async fn reload_publishes_new_access_on_existing_http_and_preserves_established_event_sessions(
) -> Result<(), ControlError> {
    let data = tempfile::tempdir().map_err(failure)?;
    let result = run(data.path(), Scenario::Publication).await;
    combine(result, data.close().map_err(failure))
}

#[tokio::test]
async fn rejected_phone_and_listener_replacements_preserve_current_access_and_bound_resources(
) -> Result<(), ControlError> {
    let data = tempfile::tempdir().map_err(failure)?;
    let result = run(data.path(), Scenario::Rejection).await;
    combine(result, data.close().map_err(failure))
}
