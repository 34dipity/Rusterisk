use super::{authorization, configured, offer, packet, response, Name};
use rusterisk_config::Identify;
use rusterisk_sip::SipError;

const OWN: &str = "127.0.0.1";
const OTHER: &str = "127.0.0.2";

fn accepted(entries: &[(&str, &str)]) -> Result<bool, SipError> {
    let identify = entries
        .iter()
        .map(|(endpoint, address)| {
            Ok(Identify {
                endpoint: (*endpoint).into(),
                address: address
                    .parse::<std::net::IpAddr>()
                    .map_err(SipError::Address)?,
            })
        })
        .collect::<Result<Vec<_>, SipError>>()?;
    let mut engine = configured("MD5", "alice", "sample", |config| {
        config.identify = identify;
    })?;
    let peer = format!("{OWN}:5098").parse()?;
    let challenged = response(&engine.receive(packet(1, "").as_bytes(), peer, 0)?)?;
    let credentials = authorization(&offer(&challenged, "MD5")?, "alice", "sample", Name::Plain)?;
    let answered = response(&engine.receive(packet(2, &credentials).as_bytes(), peer, 1)?)?;
    let code = answered.status_code.code();
    assert!(matches!(code, 200 | 401), "{code}");
    Ok(code == 200)
}

#[test]
fn a_phone_with_listed_addresses_registers_from_one_of_them() -> Result<(), SipError> {
    for (entries, expected) in [
        (&[][..], true),
        (&[("phone", OWN)], true),
        (&[("phone", OTHER), ("phone", OWN)], true),
        (&[("phone", OTHER)], false),
        (&[("another", OTHER)], true),
        (&[("phone", OTHER), ("another", OWN)], false),
    ] {
        assert_eq!(accepted(entries)?, expected, "{entries:?}");
    }
    Ok(())
}
