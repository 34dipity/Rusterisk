use super::{
    authentication::{credentials, header},
    responses::{final_response, response},
    transaction, transmitted,
};
use rusterisk_sip::{RegistrationResponse, SipError};
use std::num::NonZeroU32;

const RECEIVED: u64 = 100;
const CHALLENGE: &str =
    "WWW-Authenticate: Digest realm=\"provider.example\", nonce=\"nonce\", qop=\"auth\"\r\n";

fn received(status: u16, fields: &str) -> Result<RegistrationResponse, SipError> {
    let mut pending = transaction("udp", 0)?;
    let packet = transmitted(pending.poll(0)?)?;
    let contact = format!("Contact: {};expires=60\r\n", header(&packet, "Contact")?);
    let reply = response(&packet, status, &format!("{contact}{fields}"))?;
    final_response(pending.receive(&reply, packet.peer, RECEIVED)?)
}

#[test]
fn a_registration_renews_from_the_moment_of_its_response() -> Result<(), SipError> {
    let period = NonZeroU32::new(60).ok_or(SipError::InvalidPacket)?;
    for (now, accepted) in [(RECEIVED - 1, false), (RECEIVED, true)] {
        let receipt = received(200, "")?;
        let identity = receipt.identity().advance(99)?;
        let renewed = receipt.refresh(&[], identity, period, now);
        assert_eq!(renewed.is_ok(), accepted, "{now}");
    }
    Ok(())
}

#[test]
fn a_registration_authenticates_from_the_moment_of_its_challenge() -> Result<(), SipError> {
    for (now, accepted) in [(RECEIVED - 1, false), (RECEIVED, true)] {
        let receipt = received(401, CHALLENGE)?;
        let identity = receipt.identity().advance(99)?;
        let answered = receipt.authenticated_retry(&credentials()?, identity, "client", 1, now);
        assert_eq!(matches!(answered, Ok(Some(_))), accepted, "{now}");
        assert_eq!(answered.is_err(), !accepted, "{now}");
    }
    Ok(())
}
