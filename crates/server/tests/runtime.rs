use rusterisk_config::Config;
use rusterisk_server::runtime::Server;
use rusterisk_server::ControlError;
use rusterisk_test_support::Wait;

#[path = "runtime/reload.rs"]
mod reload;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn configuration() -> Result<Config, ControlError> {
    Config::from_toml(
        r#"
sip = "127.0.0.1:0"
http = "127.0.0.1:0"
[extensions.101]
password = "phone-a"
[extensions.102]
password = "phone-b"
[applications.app]
password = "test-password"
destinations = ["102"]
"#,
    )
    .map_err(ControlError::Configuration)
}

#[tokio::test]
async fn server_shutdown_closes_the_call_stream_and_releases_every_listener(
) -> Result<(), ControlError> {
    let config = configuration()?;
    let data = tempfile::tempdir().map_err(failure)?;
    let server = Server::bind(config, 4, data.path().to_owned()).await?;
    assert!(matches!(
        rusterisk_storage::Store::open(data.path()),
        Err(rusterisk_storage::StorageError::InUse)
    ));
    let address = server.local_addr()?;
    let sip = server.sip_listeners()?;
    let controller = server.controller();
    let task = tokio::spawn(server.run());
    let result: Result<(), ControlError> = async {
        let client =
            rusterisk_client::Client::new(&format!("http://{address}"), "app", "test-password")
                .map_err(failure)?;
        let mut events = client.events().await.map_err(failure)?;
        assert_eq!(
            events.next().await.map_err(failure)?,
            Some(rusterisk_client::CallEvent::Snapshot { calls: Vec::new() })
        );
        controller.shutdown();
        assert!(Wait::Ready
            .bounded(events.next())
            .await
            .map_err(failure)?
            .map_err(failure)?
            .is_none());
        Ok(())
    }
    .await;
    controller.shutdown();
    Wait::Shutdown
        .bounded(task)
        .await
        .map_err(failure)?
        .map_err(failure)??;
    result?;
    let http = tokio::net::TcpListener::bind(address)
        .await
        .map_err(failure)?;
    assert_eq!(http.local_addr().map_err(failure)?, address);
    for (_, address) in sip {
        let socket = tokio::net::UdpSocket::bind(address)
            .await
            .map_err(failure)?;
        assert_eq!(socket.local_addr().map_err(failure)?, address);
    }
    assert!(rusterisk_storage::Store::open(data.path()).is_ok());
    Ok(())
}

#[tokio::test]
async fn listener_startup_failure_joins_storage_before_returning() -> Result<(), ControlError> {
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(failure)?;
    let mut config = configuration()?;
    config.http.bind = occupied.local_addr().map_err(failure)?;
    let data = tempfile::tempdir().map_err(failure)?;
    assert!(Server::bind(config, 4, data.path().to_owned())
        .await
        .is_err());
    assert!(rusterisk_storage::Store::open(data.path()).is_ok());
    Ok(())
}

#[tokio::test]
async fn server_shutdown_flushes_history_before_releasing_its_store() -> Result<(), ControlError> {
    let config = configuration()?;
    let directory = tempfile::tempdir().map_err(failure)?;
    let server = Server::bind(config, 4, directory.path().to_owned()).await?;
    let controller = server.controller();
    let task = tokio::spawn(server.run());
    let result = controller
        .incoming(rusterisk_server::IncomingCall {
            id: rusterisk_api::ChannelId::try_from("short".to_owned())?,
            endpoint: "101".into(),
            caller: "100".into(),
            extension: "102".into(),
        })
        .await;
    controller.shutdown();
    task.await.map_err(failure)??;
    result?;
    let store = rusterisk_storage::Store::open(directory.path()).map_err(failure)?;
    let records = store.call_records(10).map_err(failure)?;
    assert_eq!(records.len(), 2);
    assert!(records.iter().any(|record| record.channel == "short"));
    assert!(records
        .iter()
        .all(|record| record.outcome == rusterisk_storage::CallOutcome::Completed));
    Ok(())
}

#[tokio::test]
async fn preflight_rejects_invalid_phone_profiles_before_opening_certificate_files(
) -> Result<(), ControlError> {
    let mut config = configuration()?;
    config.http.tls = Some(rusterisk_config::TlsFiles {
        certificate: "missing-certificate.pem".into(),
        private_key: "missing-key.pem".into(),
    });
    config.endpoints[0].codecs.clear();
    assert!(matches!(
        Server::validate(&config).await,
        Err(ControlError::Configuration(error)) if error.file == "rusterisk.toml"
    ));
    Ok(())
}

#[tokio::test]
async fn invalid_phone_profiles_cannot_start_storage() -> Result<(), ControlError> {
    let mut config = configuration()?;
    config.endpoints[0].auth = "unknown".into();
    let directory = tempfile::tempdir().map_err(failure)?;
    let data = directory.path().join("data");
    let result = Server::bind(config, 4, data.clone()).await;
    assert!(!data.exists());
    assert!(matches!(result, Err(ControlError::Configuration(_))));
    Ok(())
}
