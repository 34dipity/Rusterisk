use super::{failure, phones, ChildServer};
use rusterisk_server::ControlError;
use rusterisk_test_support::Wait;
use std::{net::SocketAddr, process::Command};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const REQUEST: &[u8] = b"GET /openapi.json HTTP/1.1\r\nHost: localhost\r\n\r\n";
// The server accepts up to 64 web connections, so its descriptors run out first.
const LIMITED: &str = "ulimit -n 48 && exec \"$0\" \"$@\"";

async fn request(server: SocketAddr) -> Result<TcpStream, ControlError> {
    let mut client = TcpStream::connect(server).await.map_err(failure)?;
    client.write_all(REQUEST).await.map_err(failure)?;
    let mut status = [0; 12];
    client.read_exact(&mut status).await.map_err(failure)?;
    assert_eq!(&status, b"HTTP/1.1 200");
    Ok(client)
}

async fn exercise(server: SocketAddr) -> Result<(), ControlError> {
    let mut served = Vec::with_capacity(64);
    // Linux keeps the refused client waiting, and macOS resets its connection.
    while let Ok(Ok(client)) = Wait::Quiet.bounded(request(server)).await {
        served.push(client);
    }
    assert!((1..64).contains(&served.len()));
    drop(served);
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
    server.supervise(exercise(address)).await?;
    root.close().map_err(failure)
}
