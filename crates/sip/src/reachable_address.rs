use crate::SipError;
use std::{
    fmt,
    net::{IpAddr, SocketAddr},
};

/// An address that can be the destination of a SIP request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReachableAddress(SocketAddr);

impl ReachableAddress {
    pub fn new(address: SocketAddr) -> Result<Self, SipError> {
        let ip = address.ip().to_canonical();
        if address.port() == 0 || ip.is_unspecified() || ip.is_multicast() {
            return Err(SipError::InvalidPacket);
        }
        Ok(Self(address))
    }

    pub const fn ip(self) -> IpAddr {
        self.0.ip()
    }

    pub(super) fn uri_host(self) -> String {
        match self.ip() {
            IpAddr::V4(address) => address.to_string(),
            IpAddr::V6(address) => format!("[{address}]"),
        }
    }
}

impl fmt::Display for ReachableAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}
