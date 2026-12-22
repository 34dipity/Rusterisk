use super::{contacts, response, Registrar};
use rusterisk_sip::SipError;

const FIRST: &str = "Contact: <sip:first@one.invalid>;expires=10;q=0.5\r\n";
const PHONE: &str = "127.0.0.1:5061";

fn saving() -> Result<Registrar, SipError> {
    let Registrar { engine, serial } = Registrar::new(false)?;
    Ok(Registrar {
        engine: engine.saving_registrations(),
        serial,
    })
}

#[test]
fn a_registration_stays_unanswered_and_unused_until_it_is_saved() -> Result<(), SipError> {
    let mut registrar = saving()?;
    let held = registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    assert_eq!(held.datagrams.len(), 0);
    assert!(held.events.is_empty());
    assert_eq!(registrar.engine.registered_peer("phone", 2), None);
    let query = registrar.request(PHONE.parse()?, "phone", "", None, 10)?;
    assert!(contacts(&query)?.is_empty());
    Ok(())
}

#[test]
fn a_competing_change_is_told_to_retry_while_another_one_is_saved() -> Result<(), SipError> {
    let mut registrar = saving()?;
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    let competing = registrar.request(PHONE.parse()?, "phone", FIRST, None, 10)?;
    assert_eq!(competing.datagrams.len(), 1);
    let refused = response(&competing)?;
    assert_eq!(refused.status_code.code(), 500);
    assert!(refused
        .headers
        .iter()
        .any(|header| header.name() == "Retry-After" && header.value() == "1"));
    let other = registrar.request(PHONE.parse()?, "backup", FIRST, None, 20)?;
    assert_eq!(other.datagrams.len(), 0);
    Ok(())
}
