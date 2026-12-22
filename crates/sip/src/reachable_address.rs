use crate::SipError;
use std::{
    fmt,
    net::{IpAddr, SocketAddr},
    str::FromStr,
};

/// An address that a peer can send to, for signaling or audio.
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

    pub const fn port(self) -> u16 {
        self.0.port()
    }

    /// Plain audio opens a separate control socket on the following port.
    pub(super) const fn has_control_port(self) -> bool {
        self.port() < u16::MAX
    }

    pub(super) fn uri_host(self) -> String {
        match self.ip() {
            IpAddr::V4(address) => address.to_string(),
            IpAddr::V6(address) => format!("[{address}]"),
        }
    }

    /// Formats the network, address type, and address of an `SDP` origin or connection.
    pub(super) fn sdp_connection(self) -> String {
        match self.ip() {
            IpAddr::V4(address) => format!("IN IP4 {address}"),
            IpAddr::V6(address) => format!("IN IP6 {address}"),
        }
    }
}

impl From<ReachableAddress> for SocketAddr {
    fn from(address: ReachableAddress) -> Self {
        address.0
    }
}

impl FromStr for ReachableAddress {
    type Err = SipError;

    fn from_str(source: &str) -> Result<Self, SipError> {
        Self::new(source.parse()?)
    }
}

impl fmt::Display for ReachableAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}
