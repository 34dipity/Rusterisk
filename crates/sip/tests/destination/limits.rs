use rusterisk_config::Protocol;
use rusterisk_sip::{SipError, StaticTarget, TargetHost};

fn target(source: &str) -> Result<StaticTarget, SipError> {
    StaticTarget::from_uri(Protocol::Udp, source)
}

#[test]
fn a_fixed_address_can_have_2048_octets() {
    let address = |length| format!("{:a<length$}", "sip:phone@example.test;extension=");
    assert!(target(&address(2048)).is_ok());
    assert!(matches!(target(&address(2049)), Err(SipError::Capacity)));
}

#[test]
fn a_fixed_address_refuses_every_spelling_of_a_redirecting_parameter() {
    for parameter in [
        "maddr=192.0.2.1",
        "m%61ddr=192.0.2.1",
        "%6Daddr=192.0.2.1",
        "ttl=1",
        "t%74l=1",
        "method=OPTIONS",
        "%6Dethod=OPTIONS",
    ] {
        let refused = target(&format!("sip:phone@example.test;{parameter}"));
        assert!(matches!(refused, Err(SipError::Unsupported)), "{parameter}");
    }
}

#[test]
fn a_fixed_address_names_a_host_of_1_to_1024_octets() -> Result<(), SipError> {
    let longest = "h".repeat(1024);
    for name in ["h", longest.as_str()] {
        let accepted = target(&format!("sip:phone@{name}"))?;
        assert!(matches!(accepted.host(), TargetHost::Name(host) if host == name));
    }
    for name in ["", ".", &format!("{longest}h")] {
        assert!(target(&format!("sip:phone@{name}")).is_err(), "{name}");
    }
    Ok(())
}
