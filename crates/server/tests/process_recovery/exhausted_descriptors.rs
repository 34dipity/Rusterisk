use super::{combine, failure, phones, ChildServer};
use rusterisk_config::{Config, Protocol};
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use rusterisk_test_support::Wait;
use std::{net::SocketAddr, process::Command};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpSocket, TcpStream},
};

const REQUEST: &[u8] = b"GET /openapi.json HTTP/1.1\r\nHost: localhost\r\n\r\n";
// The server accepts up to 64 web connections, so its descriptors run out first.
const LIMITED: &str = "ulimit -n 48 && exec \"$0\" \"$@\"";
const WORKER: &str = "exhausted_descriptors::stream_signaling_worker";
const WORKER_ENABLED: &str = "RUSTERISK_EXHAUSTED_DESCRIPTORS_WORKER";

async fn request(server: SocketAddr) -> Result<TcpStream, ControlError> {
    let mut client = TcpStream::connect(server).await.map_err(failure)?;
    client.write_all(REQUEST).await.map_err(failure)?;
    let mut status = [0; 12];
    client.read_exact(&mut status).await.map_err(failure)?;
    assert_eq!(&status, b"HTTP/1.1 200");
    Ok(client)
}

async fn exercise(server: SocketAddr, first: TcpStream) -> Result<(), ControlError> {
    let mut served = Vec::with_capacity(64);
    // Linux keeps the refused client waiting, and macOS resets its connection.
    while let Ok(Ok(client)) = Wait::Quiet.bounded(request(server)).await {
        served.push(client);
    }
    assert!(served.len() < 64);
    drop((first, served));
    Wait::Ready
        .bounded(request(server))
        .await
        .map_err(failure)?
        .map(drop)
}

#[tokio::test]
async fn a_server_without_free_descriptors_serves_the_next_client_after_a_release(
) -> Result<(), ControlError> {
    let root = tempfile::tempdir().map_err(failure)?;
    phones::settings(root.path(), 2)?;
    let mut limited = Command::new("/bin/sh");
    limited
        .arg("-c")
        .arg(LIMITED)
        .arg(env!("CARGO_BIN_EXE_rusterisk"));
    let mut server = ChildServer::launch(
        limited,
        root.path(),
        &root.path().join("data"),
        root.path().join("server.log"),
    )
    .await?;
    let address = server.address();
    server
        .supervise(async {
            let first = Wait::Ready
                .bounded(request(address))
                .await
                .map_err(failure)??;
            exercise(address, first).await
        })
        .await?;
    root.close().map_err(failure)
}

async fn options(server: SocketAddr, socket: TcpSocket) -> Result<(), ControlError> {
    let mut phone = socket.connect(server).await.map_err(failure)?;
    let local = phone.local_addr().map_err(failure)?;
    let request = format!("OPTIONS sip:{server} SIP/2.0\r\nVia: SIP/2.0/TCP {local};branch=z9hG4bK-{}\r\nFrom: <sip:phone@{local}>;tag=phone\r\nTo: <sip:{server}>\r\nCall-ID: options-{local}\r\nCSeq: 1 OPTIONS\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n", local.port());
    phone.write_all(request.as_bytes()).await.map_err(failure)?;
    let mut version = [0; 7];
    phone.read_exact(&mut version).await.map_err(failure)?;
    assert_eq!(&version, b"SIP/2.0");
    Ok(())
}

async fn exhaust(server: SocketAddr) -> Result<(), ControlError> {
    let phone = TcpSocket::new_v4().map_err(failure)?;
    let next = TcpSocket::new_v4().map_err(failure)?;
    let mut held = Vec::with_capacity(64);
    while let Ok(file) = std::fs::File::open("/dev/null") {
        assert!(held.len() < 64);
        held.push(file);
    }
    assert!(!matches!(
        Wait::Quiet.bounded(options(server, phone)).await,
        Ok(Ok(()))
    ));
    drop(held);
    Wait::Ready
        .bounded(options(server, next))
        .await
        .map_err(failure)?
}

#[tokio::test]
async fn stream_signaling_worker() -> Result<(), ControlError> {
    if std::env::var_os(WORKER_ENABLED).is_none() {
        return Ok(());
    }
    let mut config = Config::from_toml("sip = '127.0.0.1:0'\n[extensions.101]\npassword = 'test'")
        .map_err(failure)?;
    config.transports[0].protocol = Protocol::Tcp;
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let server = signaling.listeners()?[0].1;
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let result = exhaust(server).await;
    controller.shutdown();
    let (signaling, hub) = tokio::join!(signaling, hub);
    let hub = hub.map_err(failure)?.map_err(failure);
    combine(combine(result, signaling.map_err(failure)?), hub)
}

#[test]
fn stream_signaling_without_free_descriptors_answers_the_next_phone_after_a_release(
) -> Result<(), ControlError> {
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(LIMITED)
        .arg(std::env::current_exe().map_err(failure)?)
        .args(["--exact", WORKER, "--test-threads=1"])
        .env(WORKER_ENABLED, "1")
        .output()
        .map_err(failure)?;
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{report}");
    assert!(report.contains("1 passed"), "{report}");
    Ok(())
}
