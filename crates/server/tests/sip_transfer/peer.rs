use super::failure;
use rusterisk_server::{rtp::SocketPair, ControlError};
use std::net::{IpAddr, SocketAddr};
use tokio::net::UdpSocket;

pub(super) struct Peer {
    pub(super) signal: UdpSocket,
    pub(super) audio: SocketPair,
    advertised: IpAddr,
}

impl Peer {
    pub(super) async fn bind(bind: IpAddr, advertised: IpAddr) -> Result<Self, ControlError> {
        Ok(Self {
            signal: UdpSocket::bind((bind, 0)).await.map_err(failure)?,
            audio: SocketPair::bind(bind, 0, 0).map_err(failure)?,
            advertised,
        })
    }

    pub(super) fn contact(&self) -> Result<SocketAddr, ControlError> {
        Ok(SocketAddr::new(
            self.advertised,
            self.signal.local_addr().map_err(failure)?.port(),
        ))
    }

    pub(super) fn media(&self) -> Result<SocketAddr, ControlError> {
        Ok(SocketAddr::new(
            self.advertised,
            self.audio.local_addr().map_err(failure)?.port(),
        ))
    }

    pub(super) fn addresses(&self) -> Result<[SocketAddr; 3], ControlError> {
        Ok([
            self.signal.local_addr().map_err(failure)?,
            self.audio.local_addr().map_err(failure)?,
            self.audio.control_addr().map_err(failure)?,
        ])
    }
}

pub(super) fn phones(bob: &Peer, charlie: &Peer) -> Result<rusterisk_config::Config, ControlError> {
    with_routes(bob, charlie, "")
}

pub(super) fn with_routes(
    bob: &Peer,
    charlie: &Peer,
    routes: &str,
) -> Result<rusterisk_config::Config, ControlError> {
    let mut config = rusterisk_config::Config::from_toml(&format!(
        r#"
sip = "127.0.0.1:0"
[extensions.101]
username = "phone"
password = "test-password"
[extensions.100]
password = "bob-password"
timeout = 5
[extensions.104]
password = "consultation-password"
[extensions.200]
password = "charlie-password"
timeout = 5
[trunks.spoofed]
username = "spoofed"
password = "spoofed-password"
contact = "sip:spoofed@127.0.0.1:5070"
{routes}
"#
    ))
    .map_err(ControlError::Configuration)?;
    assert_eq!(config.http_enabled(), !routes.is_empty());
    for (number, peer) in [("100", bob), ("200", charlie)] {
        let desk = config
            .aors
            .iter_mut()
            .find(|address| address.name == number)
            .ok_or(ControlError::Invalid("Missing transfer phone"))?;
        desk.contact = Some(format!("sip:{number}@{}", peer.contact()?));
    }
    config.rtp.start = 0;
    config.rtp.end = 0;
    Ok(config)
}
