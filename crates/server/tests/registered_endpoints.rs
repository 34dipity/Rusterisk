use rsipstack::sip::SipMessage;
use rusterisk_api::diagnosis::Registration;
use rusterisk_client::Client;
use rusterisk_config::Config;
use rusterisk_server::{runtime::Server, ControlError};
use rusterisk_test_support::Wait;
use std::{future::Future, net::SocketAddr, path::Path};
use tokio::net::UdpSocket;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

async fn response(socket: &UdpSocket) -> Result<rsipstack::sip::Response, ControlError> {
    let mut bytes = [0; 16_385];
    let (size, _) = Wait::Ready
        .bounded(socket.recv_from(&mut bytes))
        .await
        .map_err(failure)?
        .map_err(failure)?;
    match SipMessage::try_from(&bytes[..size]).map_err(failure)? {
        SipMessage::Response(response) => Ok(response),
        SipMessage::Request(_) => Err(ControlError::Invalid("Expected a registration response")),
    }
}

#[path = "sip_call/registration.rs"]
mod registration;

async fn register(
    socket: &UdpSocket,
    target: SocketAddr,
    serial: u32,
    expires: u32,
) -> Result<usize, ControlError> {
    registration::register(
        socket,
        target,
        socket.local_addr().map_err(failure)?,
        "phone",
        "test-password",
        serial,
        expires,
    )
    .await
}

async fn wait_state(client: &Client, expected: Registration) -> Result<(), ControlError> {
    Wait::Ready
        .bounded(async {
            loop {
                let route = client
                    .diagnose_extension("102", "101")
                    .await
                    .map_err(failure)?;
                let [phone] = &route.destinations[..] else {
                    return Err(ControlError::Invalid("Expected one extension"));
                };
                if phone.registration == expected {
                    assert_eq!(phone.available, Some(expected == Registration::Present));
                    return Ok(());
                }
            }
        })
        .await
        .map_err(failure)?
}

async fn with_server<F>(
    data: &Path,
    scenario: impl FnOnce(Client, SocketAddr) -> F,
) -> Result<(), ControlError>
where
    F: Future<Output = Result<(), ControlError>>,
{
    let mut config = Config::from_toml(
        r#"
sip = "127.0.0.1:0"
http = "127.0.0.1:0"
[management]
username = "reader"
password = "read-password"
read_only = true
[extensions.101]
username = "phone"
password = "test-password"
[extensions.102]
password = "other-password"
"#,
    )
    .map_err(failure)?;
    config.aors[0].max_contacts = 2;
    config.aors[0].minimum_expiration = 1;
    config.aors[0].remove_existing = false;
    let server = Server::bind(config, 4, data.into()).await?;
    let client = Client::new(
        &format!("http://{}", server.local_addr()?),
        "reader",
        "read-password",
    )
    .map_err(failure)?;
    let target = server.sip_listeners()?[0].1;
    let controller = server.controller();
    let task = tokio::spawn(server.run());
    let result = scenario(client, target).await;
    controller.shutdown();
    task.await.map_err(failure)??;
    result
}

#[tokio::test]
async fn a_registration_waits_for_a_successful_save() -> Result<(), ControlError> {
    let data = tempfile::tempdir().map_err(failure)?;
    let path = data.path().join("calls.sqlite3");
    with_server(data.path(), |client, target| async move {
        let phone = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
        let journal = rusqlite::Connection::open(path).map_err(failure)?;
        let fault = "CREATE TRIGGER fault BEFORE INSERT ON registered_contacts
                     BEGIN SELECT RAISE(ABORT, 'fault'); END";
        journal.execute_batch(fault).map_err(failure)?;
        let refused = register(&phone, target, 1, 20).await;
        let status = refused.err().map(|error| error.to_string());
        assert!(status.is_some_and(|status| status.ends_with("REGISTER phone returned 500")));
        wait_state(&client, Registration::Absent).await?;
        let repaired = "DROP TRIGGER fault";
        journal.execute_batch(repaired).map_err(failure)?;
        assert_eq!(register(&phone, target, 2, 20).await?, 1);
        wait_state(&client, Registration::Present).await?;
        let count = "SELECT count(*) FROM registered_contacts WHERE transport='udp'";
        let saved: u32 = journal
            .query_row(count, [], |row| row.get(0))
            .map_err(failure)?;
        assert_eq!(saved, 1);
        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_refused_registration_reports_its_status() -> Result<(), ControlError> {
    let data = tempfile::tempdir().map_err(failure)?;
    with_server(data.path(), |client, target| async move {
        let phone = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
        let local = phone.local_addr().map_err(failure)?;
        let refused =
            registration::register(&phone, target, local, "phone", "wrong-password", 1, 20).await;
        let status = refused.err().map(|error| error.to_string());
        assert!(status.is_some_and(|status| status.ends_with("REGISTER phone returned 401")));
        wait_state(&client, Registration::Absent).await
    })
    .await
}

#[tokio::test]
async fn actual_registration_removal_and_expiration_reach_route_diagnostics(
) -> Result<(), ControlError> {
    let data = tempfile::tempdir().map_err(failure)?;
    with_server(data.path(), |client, target| async move {
        let phone = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
        let second = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
        wait_state(&client, Registration::Absent).await?;
        assert_eq!(register(&phone, target, 1, 20).await?, 1);
        wait_state(&client, Registration::Present).await?;
        assert_eq!(register(&second, target, 2, 20).await?, 2);
        wait_state(&client, Registration::Present).await?;
        assert_eq!(register(&phone, target, 3, 0).await?, 1);
        wait_state(&client, Registration::Present).await?;
        assert_eq!(register(&second, target, 4, 0).await?, 0);
        wait_state(&client, Registration::Absent).await?;
        assert_eq!(register(&phone, target, 5, 1).await?, 1);
        wait_state(&client, Registration::Present).await?;
        wait_state(&client, Registration::Absent).await
    })
    .await
}
