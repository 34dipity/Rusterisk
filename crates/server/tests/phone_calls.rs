use rusterisk_config::Config;
use rusterisk_server::{runtime::Server, ControlError};
use rusterisk_test_support::Wait;
use std::io;

const PHONES: &str = r#"
sip = "127.0.0.1:0"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
"#;

#[tokio::test]
async fn phone_service_needs_no_http_port_and_reloads_without_one() -> io::Result<()> {
    let data = tempfile::tempdir()?;
    let occupied = std::net::TcpListener::bind("127.0.0.1:0")?;
    let mut config = Config::from_toml(PHONES).map_err(io::Error::other)?;
    config.http.bind = occupied.local_addr()?;
    let server = Server::bind(config.clone(), 4, data.path().to_owned())
        .await
        .map_err(io::Error::other)?;
    assert!(matches!(
        server.local_addr(),
        Err(ControlError::Unsupported)
    ));
    let controller = server.controller();
    let serving = tokio::spawn(server.run());
    let reload = controller.reload(config).await;
    controller.shutdown();
    Wait::Shutdown
        .bounded(serving)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    reload.map_err(io::Error::other)?;
    data.close()
}
