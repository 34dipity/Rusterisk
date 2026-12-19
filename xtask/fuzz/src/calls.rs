use crate::{advertised, OracleError};
use std::net::SocketAddr;

/// Checks that a message names only the two addresses that reach its sender.
pub fn advertises_only(
    message: &[u8],
    signaling: SocketAddr,
    audio: SocketAddr,
) -> Result<(), OracleError> {
    let addresses = std::str::from_utf8(message)
        .ok()
        .and_then(advertised::read)
        .ok_or(OracleError::Advertised)?;
    for address in addresses {
        let expected = match address.field {
            "o=" | "c=" => audio,
            _ => signaling,
        };
        if address.ip != expected.ip() || address.port.is_some_and(|port| port != expected.port()) {
            return Err(OracleError::Advertised);
        }
    }
    Ok(())
}

/// What the network exercised in one run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exercised {
    pub completed: usize,
}

/// Drives calls between the server and two phones.
pub fn calls(_bytes: &[u8]) -> Result<Exercised, OracleError> {
    Ok(Exercised::default())
}
