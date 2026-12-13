use crate::{SessionSecurity, SipError};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

pub(super) enum Connection {
    Numeric(IpAddr),
    DeferredIpv6,
}

fn deferred_ipv6(value: &str) -> bool {
    let name = value.strip_suffix('.').unwrap_or(value);
    let Some((host, domain)) = name.rsplit_once('.') else {
        return false;
    };
    name.len() <= 253
        && domain.eq_ignore_ascii_case("invalid")
        && host.split('.').all(|label| {
            let bytes = label.as_bytes();
            label.len() <= 63
                && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
                && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
                && bytes
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        })
}

pub(super) fn parse(connection: &str) -> Result<Connection, SipError> {
    let address = if let Some(value) = connection.strip_prefix("IN IP4 ") {
        IpAddr::V4(value.parse()?)
    } else if let Some(value) = connection.strip_prefix("IN IP6 ") {
        if deferred_ipv6(value) {
            return Ok(Connection::DeferredIpv6);
        }
        IpAddr::V6(value.parse()?)
    } else {
        return Err(SipError::Unsupported);
    };
    if address.is_multicast() {
        return Err(SipError::Unsupported);
    }
    Ok(Connection::Numeric(address))
}

impl Connection {
    pub(super) fn remote(
        self,
        port: u16,
        security: &SessionSecurity,
    ) -> Result<SocketAddr, SipError> {
        let address = match self {
            Self::Numeric(IpAddr::V6(ip))
                if ip.is_unspecified()
                    && !(port == 9 && matches!(security, SessionSecurity::WebRtc(_))) =>
            {
                return Err(SipError::Unsupported);
            }
            Self::Numeric(address) => address,
            // The transport treats this internal address as a missing destination.
            Self::DeferredIpv6 => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        Ok(SocketAddr::new(address, port))
    }
}
