use super::failure;
use rusterisk_server::ControlError;
use rusterisk_test_support::Wait;
use std::{io::ErrorKind, net::SocketAddr, time::Duration};
use tokio::net::UdpSocket;

/// Binds every address again to show that its former socket closed.
///
/// Another test can receive a released port, or start a child process that inherits an open socket.
/// Both end with that test, so the limit exceeds the longest call test and rejects only a lasting socket.
/// A caller with a shorter scenario limit reports that limit instead.
pub(super) async fn rebind(
    addresses: impl IntoIterator<Item = SocketAddr>,
) -> Result<(), ControlError> {
    let mut rebound = Vec::new();
    for address in addresses {
        let mut attempts = tokio::time::interval(Duration::from_millis(5));
        let socket = Wait::Shutdown
            .bounded(async {
                loop {
                    attempts.tick().await;
                    match UdpSocket::bind(address).await {
                        Err(error) if error.kind() == ErrorKind::AddrInUse => {}
                        bound => return bound,
                    }
                }
            })
            .await
            .map_err(|_| failure(format!("rebind {address}: still in use")))?
            .map_err(|error| failure(format!("rebind {address}: {error}")))?;
        rebound.push(socket);
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_address_passes_only_after_its_socket_closes() -> Result<(), ControlError> {
    let open = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
    let address = open.local_addr().map_err(failure)?;
    assert_eq!(
        rebind([address]).await,
        Err(failure(format!("rebind {address}: still in use")))
    );
    // The first attempt runs before the socket closes.
    let closing = async {
        drop(open);
        Ok(())
    };
    tokio::try_join!(rebind([address]), closing)?;
    Ok(())
}
