use super::{response, Registrar};
use rusterisk_sip::SipError;

const CONTACT: &str = "Contact: <sip:first@one.invalid>\r\n";

fn status(registrar: &mut Registrar, sequence: u32) -> Result<u16, SipError> {
    let output = registrar.request_identity(
        "127.0.0.1:5061".parse()?,
        "phone",
        CONTACT,
        ("sequence-limit", sequence),
        0,
    )?;
    Ok(response(&output)?.status_code.code())
}

#[test]
fn a_registration_sequence_stays_below_two_to_the_31st() -> Result<(), SipError> {
    let mut registrar = Registrar::new(false)?;
    assert_eq!(status(&mut registrar, (1 << 31) - 2)?, 200);
    let mut registrar = Registrar::new(false)?;
    assert_eq!(status(&mut registrar, (1 << 31) - 1)?, 400);
    Ok(())
}
