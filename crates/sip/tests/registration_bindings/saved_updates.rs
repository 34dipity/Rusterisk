use super::{contacts, Registrar};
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
