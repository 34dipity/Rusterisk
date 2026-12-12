use super::NativeMediaProfile;
use crate::ControlError;
use rusterisk_config::Config;
use std::net::{IpAddr, Ipv4Addr};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const LAN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
const INTERFACE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 20));

struct Arrangement {
    signaling: IpAddr,
    external: Option<IpAddr>,
    webrtc: bool,
}

fn bind_ip(arrangement: &Arrangement) -> Result<IpAddr, ControlError> {
    let mut config = Config::from_toml(if arrangement.webrtc {
        "origins = ['https://browser.example']\n[extensions.101]\npassword = 'test'\nwebrtc = true"
    } else {
        "[extensions.101]\npassword = 'test'"
    })
    .map_err(ControlError::Configuration)?;
    config.transports[0].external_media_address = arrangement.external;
    config.transports[0].bind.set_ip(arrangement.signaling);
    Ok(NativeMediaProfile::requested(&config, "101")?.bind_ip())
}

#[test]
fn a_browser_endpoint_behind_loopback_signaling_binds_media_to_the_external_address(
) -> Result<(), ControlError> {
    let address = bind_ip(&Arrangement {
        signaling: LOOPBACK,
        external: Some(LAN),
        webrtc: true,
    })?;
    assert_eq!(address, LAN);
    Ok(())
}

#[test]
fn a_browser_endpoint_without_an_external_address_keeps_the_signaling_address(
) -> Result<(), ControlError> {
    let address = bind_ip(&Arrangement {
        signaling: LOOPBACK,
        external: None,
        webrtc: true,
    })?;
    assert_eq!(address, LOOPBACK);
    Ok(())
}

#[test]
fn a_packet_audio_endpoint_behind_loopback_signaling_keeps_the_signaling_address(
) -> Result<(), ControlError> {
    let address = bind_ip(&Arrangement {
        signaling: LOOPBACK,
        external: Some(LAN),
        webrtc: false,
    })?;
    assert_eq!(address, LOOPBACK);
    Ok(())
}

#[test]
fn a_browser_endpoint_on_an_interface_address_keeps_the_signaling_address(
) -> Result<(), ControlError> {
    let address = bind_ip(&Arrangement {
        signaling: INTERFACE,
        external: Some(LAN),
        webrtc: true,
    })?;
    assert_eq!(address, INTERFACE);
    Ok(())
}
