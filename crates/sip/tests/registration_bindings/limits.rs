use super::{contacts, registration, response, Registrar};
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

#[test]
fn an_address_needs_its_shortest_period_below_its_longest() -> Result<(), SipError> {
    for (minimum, maximum, expected) in [(60, 60, 200), (61, 60, 400)] {
        let mut config = registration(2, false)?;
        config.aors[0].minimum_expiration = minimum;
        config.aors[0].maximum_expiration = maximum;
        config.aors[0].default_expiration = 60;
        let mut registrar = Registrar::from_config(config);
        assert_eq!(status(&mut registrar, 1)?, expected, "{minimum} {maximum}");
    }
    Ok(())
}

#[test]
fn a_registration_states_one_decimal_period() -> Result<(), SipError> {
    for (headers, accepted) in [
        ("Expires: 60\r\n", true),
        ("Expires: 60\r\nExpires: 60\r\n", false),
        ("Expires: +60\r\n", false),
        ("Expires: 4294967296\r\n", false),
    ] {
        let mut registrar = Registrar::new(false)?;
        let answered = registrar
            .request_identity(
                "127.0.0.1:5061".parse()?,
                "phone",
                &format!("{CONTACT}{headers}"),
                ("period-limit", 1),
                0,
            )
            .and_then(|output| response(&output));
        assert_eq!(
            answered.is_ok_and(|response| response.status_code.code() == 200),
            accepted,
            "{headers}"
        );
    }
    Ok(())
}

#[test]
fn a_binding_ends_at_its_exact_expiry() -> Result<(), SipError> {
    let peer = "127.0.0.1:5061".parse()?;
    for (now, remaining) in [(10_999, 1), (11_000, 0)] {
        let mut registrar = Registrar::new(false)?;
        registrar.request(peer, "phone", CONTACT, Some(11), 0)?;
        let listed = contacts(&registrar.request(peer, "phone", "", None, now)?)?;
        assert_eq!(listed.len(), remaining, "{now}");
    }
    Ok(())
}
