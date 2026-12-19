use super::{
    responses::{final_response, response},
    settings, transaction, transmitted,
};
use rusterisk_sip::{Datagram, RegistrationIdentity, RegistrationTransaction, SipError};

fn named(user: &str) -> Result<Datagram, SipError> {
    let mut changed = settings("udp", 3600)?;
    changed.contact_user = user.into();
    let mut pending = RegistrationTransaction::new(
        &changed,
        "127.0.0.1:5068".parse()?,
        "127.0.0.2:5070".parse()?,
        RegistrationIdentity::new(0, 1, 0)?,
        0,
    )?;
    transmitted(pending.poll(0)?)
}

#[test]
fn a_contact_user_keeps_256_octets_and_whole_percent_escapes() -> Result<(), SipError> {
    let longest = "u".repeat(256);
    for user in [longest.as_str(), "li%6Ee", "%4a%4B"] {
        let packet = named(user)?;
        let wire = std::str::from_utf8(&packet.bytes)?;
        assert!(wire.contains(&format!("Contact: <sip:{user}@")), "{user}");
    }
    assert!(matches!(named(&"u".repeat(257)), Err(SipError::Capacity)));
    for user in ["%", "%6", "%6g", "%g6", "line%6"] {
        assert!(
            matches!(named(user), Err(SipError::InvalidPacket)),
            "{user}"
        );
    }
    Ok(())
}

#[test]
fn a_completed_request_waits_until_its_last_moment() -> Result<(), SipError> {
    let mut pending = transaction("udp", 0)?;
    let packet = transmitted(pending.poll(0)?)?;
    final_response(pending.receive(&response(&packet, 200, "")?, packet.peer, 1000)?)?;
    assert!(pending.poll(5999)?.is_none());
    assert!(!pending.is_finished());
    assert!(pending.poll(6000)?.is_none());
    assert!(pending.is_finished());
    Ok(())
}

#[test]
fn a_response_can_arrive_in_the_moment_of_its_request_and_not_before() -> Result<(), SipError> {
    let mut pending = transaction("udp", 1000)?;
    let packet = transmitted(pending.poll(1000)?)?;
    let reply = response(&packet, 200, "")?;
    assert!(matches!(
        pending.receive(&reply, packet.peer, 999),
        Err(SipError::InvalidPacket)
    ));
    assert_eq!(
        final_response(pending.receive(&reply, packet.peer, 1000)?)?.status(),
        200
    );
    Ok(())
}
