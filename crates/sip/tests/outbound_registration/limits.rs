use super::{
    responses::{final_response, response},
    settings, transaction, transmitted,
};
use rusterisk_sip::{
    Datagram, RegistrationIdentity, RegistrationTransaction, RegistrationTransactionEvent,
    SipError, MAX_MESSAGE,
};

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

#[test]
fn a_registration_response_can_fill_one_message() -> Result<(), SipError> {
    for (length, accepted) in [(MAX_MESSAGE, true), (MAX_MESSAGE + 1, false)] {
        let mut pending = transaction("udp", 0)?;
        let packet = transmitted(pending.poll(0)?)?;
        let shortest = response(&packet, 200, "Subject: \r\n")?.len();
        let padding = length.checked_sub(shortest).ok_or(SipError::Capacity)?;
        let reply = response(
            &packet,
            200,
            &format!("Subject: {}\r\n", "s".repeat(padding)),
        )?;
        assert_eq!(reply.len(), length);
        let received = pending.receive(&reply, packet.peer, 0);
        assert_eq!(
            matches!(
                received,
                Ok(Some(RegistrationTransactionEvent::Response(_)))
            ),
            accepted,
            "{length}"
        );
        assert_eq!(
            matches!(received, Err(SipError::Capacity)),
            !accepted,
            "{length}"
        );
    }
    Ok(())
}

#[test]
fn a_registration_response_has_a_status_from_100_to_699() -> Result<(), SipError> {
    for status in [99, 700] {
        let mut pending = transaction("udp", 0)?;
        let packet = transmitted(pending.poll(0)?)?;
        let reply = response(&packet, status, "")?;
        assert!(pending.receive(&reply, packet.peer, 1).is_err(), "{status}");
        let mut retired = pending
            .prepare_retirement(1)?
            .ok_or(SipError::InvalidPacket)?;
        assert!(retired.receive(&reply, packet.peer, 1).is_err(), "{status}");
    }
    Ok(())
}
