use std::{io, net::SocketAddr, time::Duration};
use tokio::net::{TcpListener, TcpStream};

/// Gives the system time to release a resource before the next attempt.
const PAUSE: Duration = Duration::from_secs(1);

/// Reports an error of one waiting connection, which leaves the next connection unaffected.
fn ended_connection(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::HostUnreachable
            | io::ErrorKind::NetworkDown
            | io::ErrorKind::NetworkUnreachable
    )
}

/// Logs a refused connection and returns the pause that the listener needs before its next attempt.
pub(crate) fn pause_after(error: &io::Error) -> Option<Duration> {
    tracing::warn!(%error, "incoming connection refused");
    (!ended_connection(error)).then_some(PAUSE)
}

/// Waits for the next connection and keeps the listener open when the system refuses one.
pub(crate) async fn accept(listener: &TcpListener) -> (TcpStream, SocketAddr) {
    loop {
        match listener.accept().await {
            Ok(accepted) => return accepted,
            Err(error) => {
                if let Some(pause) = pause_after(&error) {
                    tokio::time::sleep(pause).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{pause_after, PAUSE};
    use std::io::{Error, ErrorKind};

    #[test]
    fn an_error_of_one_connection_needs_no_pause() {
        for kind in [
            ErrorKind::ConnectionAborted,
            ErrorKind::ConnectionRefused,
            ErrorKind::ConnectionReset,
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkDown,
            ErrorKind::NetworkUnreachable,
        ] {
            assert_eq!(pause_after(&Error::from(kind)), None, "{kind}");
        }
    }

    #[test]
    fn an_exhausted_resource_needs_a_pause() {
        for kind in [ErrorKind::OutOfMemory, ErrorKind::Other] {
            assert_eq!(pause_after(&Error::from(kind)), Some(PAUSE), "{kind}");
        }
    }
}
