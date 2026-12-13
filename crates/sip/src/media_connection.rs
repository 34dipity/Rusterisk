use crate::SipError;
use std::net::IpAddr;

pub(super) fn parse(connection: &str) -> Result<IpAddr, SipError> {
    let address = if let Some(value) = connection.strip_prefix("IN IP4 ") {
        IpAddr::V4(value.parse()?)
    } else if let Some(value) = connection.strip_prefix("IN IP6 ") {
        IpAddr::V6(value.parse()?)
    } else {
        return Err(SipError::Unsupported);
    };
    if address.is_multicast() {
        return Err(SipError::Unsupported);
    }
    Ok(address)
}
