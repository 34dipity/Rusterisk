use base64::Engine;
use http_body_util::{BodyExt, Full};
use hyper::header::HeaderValue;
use hyper::{body::Bytes, client::conn::http1::SendRequest, Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use rusterisk_config::Config;
use rusterisk_server::{rtp::SocketPair, runtime::Server, ControlError, Controller};
use rusterisk_test_support::Wait;
use std::{net::SocketAddr, path::Path};
use tokio::{net::TcpStream, task::JoinHandle};

#[path = "sip_call/wire.rs"]
mod wire;
use wire::response;
#[path = "process_recovery/phones.rs"]
mod phones;
#[path = "sip_call/registration.rs"]
mod registration;

const RELOAD: &str = "/rusterisk/configuration/reload";
const RUNTIME: &str = "/rusterisk/diagnostics/runtime";
const FILE: &str = "rusterisk.toml";
const OLD: Access = Access {
    user: "writer",
    password: "running-password",
    origin: "https://running.example",
};
const REPLACEMENT: Access = Access {
    user: "writer",
    password: "replacement-password",
    origin: "https://replacement.example",
};
const READER: Access = Access {
    user: "reader",
    password: "reader-password",
    origin: OLD.origin,
};

#[derive(Clone, Copy)]
struct Access {
    user: &'static str,
    password: &'static str,
    origin: &'static str,
}

enum Source {
    Directory,
    Embedded,
    ReadOnly,
}

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn verify(condition: bool, message: &'static str) -> Result<(), ControlError> {
    condition
        .then_some(())
        .ok_or(ControlError::Invalid(message))
}

fn combine<T>(
    primary: Result<T, ControlError>,
    cleanup: Result<(), ControlError>,
) -> Result<T, ControlError> {
    match (primary, cleanup) {
        (primary, Ok(())) => primary,
        (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(cleanup)) => Err(failure(format!(
            "{primary}; configuration reload cleanup failed: {cleanup}"
        ))),
    }
}

async fn joined(mut task: JoinHandle<Result<(), ControlError>>) -> Result<(), ControlError> {
    match Wait::Shutdown.bounded(&mut task).await {
        Ok(result) => result.map_err(failure)?,
        Err(primary) => {
            task.abort();
            let primary = Err(failure(primary));
            match task.await {
                Ok(cleanup) => combine(primary, cleanup),
                Err(error) if error.is_cancelled() => primary,
                Err(error) => combine(primary, Err(failure(error))),
            }
        }
    }
}

fn write_configuration(
    directory: &Path,
    access: Access,
    read_only: bool,
) -> Result<(), ControlError> {
    phones::settings(directory, 4)?;
    let path = directory.join(FILE);
    let contents = std::fs::read_to_string(&path).map_err(failure)?;
    let (_, extensions) = contents
        .split_once("[extensions.100]")
        .ok_or(ControlError::Invalid("Missing phone settings"))?;
    std::fs::write(
        path,
        format!(
            r#"
sip = "127.0.0.1:0"
http = "127.0.0.1:0"
origins = ["{}"]
[management]
username = "{}"
password = "{}"
read_only = {read_only}
[extensions.100]{extensions}"#,
            access.origin, access.user, access.password
        ),
    )
    .map_err(failure)
}

fn authorization(access: Access) -> Result<HeaderValue, ControlError> {
    let encoded = base64::engine::general_purpose::STANDARD
        .encode(format!("{}:{}", access.user, access.password));
    let mut value = HeaderValue::from_str(&format!("Basic {encoded}")).map_err(failure)?;
    value.set_sensitive(true);
    Ok(value)
}

struct Reply {
    status: StatusCode,
    bytes: Vec<u8>,
}

impl Reply {
    fn status(self, expected: StatusCode) -> Result<Vec<u8>, ControlError> {
        if self.status != expected {
            return Err(failure(format!(
                "Configuration request returned {}; expected {expected}",
                self.status
            )));
        }
        Ok(self.bytes)
    }
}

struct HttpConnection {
    address: SocketAddr,
    sender: SendRequest<Full<Bytes>>,
    connection: JoinHandle<Result<(), ControlError>>,
}

impl HttpConnection {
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

    async fn request(
        &mut self,
        method: Method,
        path: &str,
        access: Option<Access>,
        body: &str,
    ) -> Result<Reply, ControlError> {
        Wait::Shutdown
            .bounded(async {
                let mut request = Request::builder()
                    .method(method)
                    .uri(path)
                    .header("Host", self.address.to_string());
                if let Some(access) = access {
                    request = request
                        .header("Authorization", authorization(access)?)
                        .header("Origin", access.origin);
                }
                let request = request
                    .body(Full::new(Bytes::copy_from_slice(body.as_bytes())))
                    .map_err(failure)?;
                let response = self.sender.send_request(request).await.map_err(failure)?;
                let status = response.status();
                let mut body = response.into_body();
                let mut bytes = Vec::new();
                while let Some(frame) = body.frame().await {
                    if let Some(data) = frame.map_err(failure)?.data_ref() {
                        let length = bytes
                            .len()
                            .checked_add(data.len())
                            .ok_or(ControlError::Capacity)?;
                        if length > 16_384 {
                            return Err(ControlError::Capacity);
                        }
                        bytes.extend_from_slice(data);
                    }
                }
                Ok(Reply { status, bytes })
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

struct Fixture {
    directory: tempfile::TempDir,
    config_directory: std::path::PathBuf,
    http: SocketAddr,
    sip: SocketAddr,
    controller: Controller,
    server: JoinHandle<Result<(), ControlError>>,
    connection: Option<HttpConnection>,
}

impl Fixture {
    async fn new(source: Source) -> Result<Self, ControlError> {
        let directory = tempfile::tempdir().map_err(failure)?;
        let config_directory = directory.path().join("startup settings");
        let data = directory.path().join("owned data");
        std::fs::create_dir(&config_directory).map_err(failure)?;
        let read_only = matches!(source, Source::ReadOnly);
        let user = if read_only { READER } else { OLD };
        write_configuration(&config_directory, user, read_only)?;
        let server = match source {
            Source::Embedded => {
                Server::bind(Config::load(&config_directory).map_err(failure)?, 4, data).await?
            }
            Source::Directory | Source::ReadOnly => {
                Server::bind_from_directory(config_directory.clone(), 4, data).await?
            }
        };
        Ok(Self {
            directory,
            config_directory,
            http: server.local_addr()?,
            sip: server.sip_listeners()?[0].1,
            controller: server.controller(),
            server: tokio::spawn(server.run()),
            connection: None,
        })
    }

    async fn connect(&mut self) -> Result<(), ControlError> {
        if self.connection.is_some() {
            return Err(ControlError::Conflict("HTTP connection already owned"));
        }
        self.connection = Some(HttpConnection::connect(self.http).await?);
        Ok(())
    }

    async fn request(
        &mut self,
        method: Method,
        path: &str,
        access: Option<Access>,
        body: &str,
    ) -> Result<Reply, ControlError> {
        self.connection
            .as_mut()
            .ok_or(ControlError::Invalid("HTTP connection missing"))?
            .request(method, path, access, body)
            .await
    }

    async fn compare_offline_rejection(&mut self, expected_file: &str) -> Result<(), ControlError> {
        let error = Config::load(&self.config_directory)
            .err()
            .ok_or(ControlError::Invalid(
                "Offline validation accepted a broken input",
            ))?;
        assert_eq!(error.file, expected_file);
        let body = self
            .request(Method::POST, RELOAD, Some(OLD), "")
            .await?
            .status(StatusCode::UNPROCESSABLE_ENTITY)?;
        let rejected: serde_json::Value = serde_json::from_slice(&body)?;
        assert_eq!(rejected["file"], error.file);
        assert_eq!(rejected["line"], error.line);
        assert_eq!(rejected["reason"], error.reason);
        Ok(())
    }

    fn replace_files(&self, access: Access) -> Result<(), ControlError> {
        write_configuration(&self.config_directory, access, false)
    }

    async fn finish(self, primary: Result<(), ControlError>) -> Result<(), ControlError> {
        let mut result = primary;
        if let Some(connection) = self.connection {
            result = combine(result, connection.close().await);
        }
        self.controller.shutdown();
        result = combine(result, joined(self.server).await);
        result = combine(
            result,
            std::net::TcpListener::bind(self.http)
                .map(drop)
                .map_err(failure),
        );
        result = combine(
            result,
            std::net::UdpSocket::bind(self.sip)
                .map(drop)
                .map_err(failure),
        );
        result = combine(
            result,
            rusterisk_storage::Store::open(&self.directory.path().join("owned data"))
                .map(drop)
                .map_err(failure),
        );
        combine(result, self.directory.close().map_err(failure))
    }
}

#[tokio::test]
async fn a_read_only_account_cannot_publish_new_phone_settings() -> Result<(), ControlError> {
    let mut fixture = Fixture::new(Source::ReadOnly).await?;
    let result = async {
        fixture.connect().await?;
        fixture
            .request(Method::POST, RELOAD, Some(READER), "")
            .await?
            .status(StatusCode::FORBIDDEN)?;
        fixture
            .request(Method::GET, RUNTIME, Some(READER), "")
            .await?
            .status(StatusCode::OK)?;
        Ok(())
    }
    .await;
    fixture.finish(result).await
}

#[tokio::test]
async fn directory_reload_preserves_the_registration_realm() -> Result<(), ControlError> {
    let mut fixture = Fixture::new(Source::Directory).await?;
    let result = async {
        let realm = registration_realm(fixture.sip).await?;
        fixture.connect().await?;
        fixture.replace_files(REPLACEMENT)?;
        fixture
            .request(Method::POST, RELOAD, Some(OLD), "")
            .await?
            .status(StatusCode::NO_CONTENT)?;
        verify(
            registration_realm(fixture.sip).await? == realm,
            "Reload changed the phone realm",
        )
    }
    .await;
    fixture.finish(result).await
}

#[tokio::test]
async fn embedded_reload_preserves_the_registration_realm() -> Result<(), ControlError> {
    let fixture = Fixture::new(Source::Embedded).await?;
    let result = async {
        let realm = registration_realm(fixture.sip).await?;
        fixture.replace_files(REPLACEMENT)?;
        fixture
            .controller
            .reload(Config::load(&fixture.config_directory).map_err(failure)?)
            .await?;
        verify(
            registration_realm(fixture.sip).await? == realm,
            "Reload changed the phone realm",
        )
    }
    .await;
    fixture.finish(result).await
}

async fn registration_realm(target: SocketAddr) -> Result<String, ControlError> {
    use rsipstack::sip::{headers::typed::WwwAuthenticate, HeadersExt};
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0")
        .await
        .map_err(failure)?;
    let local = socket.local_addr().map_err(failure)?;
    let id = uuid::Uuid::new_v4();
    let query = format!("REGISTER sip:{target} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bK-{id};rport\r\nFrom: <sip:100@localhost>;tag=desk\r\nTo: <sip:100@localhost>\r\nCall-ID: {id}\r\nCSeq: 1 REGISTER\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n");
    socket
        .send_to(query.as_bytes(), target)
        .await
        .map_err(failure)?;
    let reply = response(&socket).await?;
    verify(
        reply.status_code.code() == 401,
        "Expected a registration challenge",
    )?;
    let header = reply
        .www_authenticate_header()
        .ok_or(ControlError::Invalid("Missing challenge"))?;
    Ok(WwwAuthenticate::parse(header.value())
        .map_err(failure)?
        .realm)
}

async fn startup_realm(directory: &Path) -> Result<String, ControlError> {
    let server =
        Server::bind_from_directory(directory.to_owned(), 4, directory.join("data")).await?;
    let target = server.sip_listeners()?[0].1;
    let controller = server.controller();
    let task = tokio::spawn(server.run());
    let result = registration_realm(target).await;
    controller.shutdown();
    combine(result, joined(task).await)
}

#[tokio::test]
async fn the_registration_realm_follows_the_database_across_restarts() -> Result<(), ControlError> {
    let left = tempfile::tempdir().map_err(failure)?;
    let right = tempfile::tempdir().map_err(failure)?;
    for directory in [&left, &right] {
        phones::settings(directory.path(), 2)?;
    }
    let realm = startup_realm(left.path()).await?;
    assert_ne!(realm, startup_realm(right.path()).await?);
    assert_eq!(realm, startup_realm(left.path()).await?);
    let id = realm
        .strip_prefix("rusterisk.")
        .and_then(|name| name.strip_suffix(".invalid"))
        .ok_or(ControlError::Invalid("Unexpected phone realm"))?;
    assert_eq!(id.len(), 32);
    assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
    Ok(())
}

#[tokio::test]
async fn embedded_servers_report_an_unavailable_directory_reload_source() -> Result<(), ControlError>
{
    let mut fixture = Fixture::new(Source::Embedded).await?;
    let primary = async {
        fixture.connect().await?;
        fixture
            .request(Method::POST, RELOAD, Some(OLD), "")
            .await?
            .status(StatusCode::NOT_IMPLEMENTED)?;
        fixture
            .request(Method::GET, RUNTIME, Some(OLD), "")
            .await?
            .status(StatusCode::OK)?;
        Ok(())
    }
    .await;
    fixture.finish(primary).await
}

#[tokio::test]
async fn directory_reload_checks_current_access_and_preserves_connections_and_calls(
) -> Result<(), ControlError> {
    let mut fixture = Fixture::new(Source::Directory).await?;
    let primary = async {
        fixture.connect().await?;
        for (access, path, body, expected) in [
            (None, RELOAD, "", StatusCode::UNAUTHORIZED),
            (
                Some(Access {
                    origin: "https://unlisted.example",
                    ..OLD
                }),
                RELOAD,
                "",
                StatusCode::FORBIDDEN,
            ),
            (Some(OLD), RELOAD, "{}", StatusCode::BAD_REQUEST),
            (
                Some(OLD),
                "/rusterisk/configuration/reload?directory=other",
                "",
                StatusCode::BAD_REQUEST,
            ),
        ] {
            fixture
                .request(Method::POST, path, access, body)
                .await?
                .status(expected)?;
        }
        let app = phones::client(fixture.http)?;
        let first = phones::dial(&app, fixture.sip, 0).await?;
        fixture.replace_files(REPLACEMENT)?;
        let bytes = fixture
            .request(Method::POST, RELOAD, Some(OLD), "")
            .await?
            .status(StatusCode::NO_CONTENT)?;
        verify(bytes.is_empty(), "Reload 204 carried response content")?;
        fixture
            .request(Method::GET, RUNTIME, Some(REPLACEMENT), "")
            .await?
            .status(StatusCode::OK)?;
        fixture
            .request(
                Method::GET,
                RUNTIME,
                Some(Access {
                    password: OLD.password,
                    ..REPLACEMENT
                }),
                "",
            )
            .await?
            .status(StatusCode::UNAUTHORIZED)?;
        fixture
            .request(
                Method::GET,
                RUNTIME,
                Some(Access {
                    origin: OLD.origin,
                    ..REPLACEMENT
                }),
                "",
            )
            .await?
            .status(StatusCode::FORBIDDEN)?;
        let calls = phones::current(&app).await?;
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, first.id);
        let other = phones::dial(&app, fixture.sip, 1).await?;
        let mut ports = Vec::new();
        for phone in first.phones.iter().chain(&other.phones) {
            ports.push(phone.target);
            ports.push(phone.audio.local_addr().map_err(failure)?);
        }
        first.end(&app).await?;
        other.end(&app).await?;
        Wait::Ready
            .bounded(fixture.controller.wait_until_idle())
            .await
            .map_err(failure)??;
        for address in ports {
            let _free = std::net::UdpSocket::bind(address).map_err(failure)?;
        }
        Ok(())
    }
    .await;
    fixture.finish(primary).await
}

#[tokio::test]
async fn directory_reload_applies_the_offline_file_contract_before_replacing_settings(
) -> Result<(), ControlError> {
    let mut fixture = Fixture::new(Source::Directory).await?;
    let primary = async {
        fixture.connect().await?;
        let path = fixture.config_directory.join(FILE);
        std::fs::remove_file(&path).map_err(failure)?;
        fixture.compare_offline_rejection(FILE).await?;
        std::fs::create_dir(&path).map_err(failure)?;
        fixture.compare_offline_rejection(FILE).await?;
        std::fs::remove_dir(&path).map_err(failure)?;
        std::fs::write(&path, vec![b' '; 1024 * 1024 + 1]).map_err(failure)?;
        fixture.compare_offline_rejection(FILE).await?;
        fixture.replace_files(OLD)?;
        fixture
            .request(Method::POST, RELOAD, Some(OLD), "")
            .await?
            .status(StatusCode::NO_CONTENT)?;
        Ok(())
    }
    .await;
    fixture.finish(primary).await
}

#[tokio::test]
async fn invalid_directory_settings_report_their_position_and_preserve_running_state(
) -> Result<(), ControlError> {
    let mut fixture = Fixture::new(Source::Directory).await?;
    let result = async {
        fixture.connect().await?;
        let app = phones::client(fixture.http)?;
        let pair = phones::dial(&app, fixture.sip, 0).await?;
        fixture.replace_files(REPLACEMENT)?;
        let path = fixture.config_directory.join(FILE);
        let source = std::fs::read_to_string(&path).map_err(failure)?;
        std::fs::write(&path, format!("{source}\nunexpected = true\n")).map_err(failure)?;
        fixture.compare_offline_rejection(FILE).await?;
        fixture
            .request(Method::GET, RUNTIME, Some(OLD), "")
            .await?
            .status(StatusCode::OK)?;
        fixture
            .request(
                Method::GET,
                RUNTIME,
                Some(Access {
                    password: REPLACEMENT.password,
                    ..OLD
                }),
                "",
            )
            .await?
            .status(StatusCode::UNAUTHORIZED)?;
        let active = phones::current(&app).await?;
        assert_eq!(active[0].id, pair.id);
        pair.end(&app).await?;
        Ok(())
    }
    .await;
    fixture.finish(result).await
}
