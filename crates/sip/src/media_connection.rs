use crate::{SessionSecurity, SipError};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

pub(super) enum Connection {
    Numeric(IpAddr),
    Multicast,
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

fn split(value: &str) -> (&str, Option<&str>) {
    value
        .split_once('/')
        .map_or((value, None), |(value, scope)| (value, Some(scope)))
}

fn positive(value: &str) -> Option<u32> {
    if value.starts_with('0') || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// `RFC 8866` section 9 requires a lifetime for `IP4` and allows an address count for both families.
fn multicast_scope(remote: IpAddr, scope: Option<&str>) -> bool {
    let count = match (remote, scope) {
        (IpAddr::V4(_), None) => return false,
        (IpAddr::V4(_), Some(scope)) => {
            let (lifetime, count) = split(scope);
            if lifetime != "0" && positive(lifetime).is_none_or(|lifetime| lifetime > 255) {
                return false;
            }
            count
        }
        (IpAddr::V6(_), count) => count,
    };
    count.is_none_or(|count| positive(count).is_some())
}

pub(super) fn parse(connection: &str) -> Result<Connection, SipError> {
    let (address, scope) = if let Some(value) = connection.strip_prefix("IN IP4 ") {
        let (address, scope) = split(value);
        (IpAddr::V4(address.parse()?), scope)
    } else if let Some(value) = connection.strip_prefix("IN IP6 ") {
        if deferred_ipv6(value) {
            return Ok(Connection::DeferredIpv6);
        }
        let (address, scope) = split(value);
        (IpAddr::V6(address.parse()?), scope)
    } else {
        return Err(SipError::Unsupported);
    };
    if address.is_multicast() && multicast_scope(address, scope) {
        Ok(Connection::Multicast)
    } else if address.is_multicast() || scope.is_some() {
        Err(SipError::InvalidPacket)
    } else {
        Ok(Connection::Numeric(address))
    }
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
            Self::Multicast => return Err(SipError::Unsupported),
            // The transport treats this internal address as a missing destination.
            Self::DeferredIpv6 => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        Ok(SocketAddr::new(address, port))
    }
}
