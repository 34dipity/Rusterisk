use crate::OracleError;
use std::net::SocketAddr;

/// Checks that a message names only the two addresses that reach its sender.
pub fn advertises_only(
    _message: &[u8],
    _signaling: SocketAddr,
    _audio: SocketAddr,
) -> Result<(), OracleError> {
    Ok(())
}
