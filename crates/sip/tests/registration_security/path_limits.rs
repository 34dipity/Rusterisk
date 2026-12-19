use super::{response, Registrar};
use rusterisk_config::Protocol;
use rusterisk_sip::SipError;

fn accepted(path: &str) -> Result<bool, SipError> {
    let mut registrar = Registrar::new(Protocol::Tls)?;
    let output = registrar.request(
        "sips:provider.example",
        &format!("Contact: <sips:device@peer.invalid>\r\nPath: {path}\r\n"),
        0,
    )?;
    let code = response(&output)?.status_code.code();
    assert!(matches!(code, 200 | 400), "{code}");
    Ok(code == 200)
}

#[test]
fn a_registration_path_stays_within_its_limits() -> Result<(), SipError> {
    const ADDRESS: &str = "sips:first@one.invalid;lr";
    let address = |length| format!("<{:a<length$}>", format!("{ADDRESS};extension="));
    let list = |count, separator: &str| {
        (0..count)
            .map(|index| format!("name{index}=value"))
            .collect::<Vec<_>>()
            .join(separator)
    };
    for (within, above) in [
        (address(2048), address(2049)),
        (
            format!("<{ADDRESS}>;{}", list(32, ";")),
            format!("<{ADDRESS}>;{}", list(33, ";")),
        ),
        (
            format!("<{ADDRESS};{}>", list(31, ";")),
            format!("<{ADDRESS};{}>", list(32, ";")),
        ),
        (
            format!("<{ADDRESS}?{}>", list(16, "&")),
            format!("<{ADDRESS}?{}>", list(17, "&")),
        ),
    ] {
        assert!(accepted(&within)?, "{within}");
        assert!(!accepted(&above)?, "{above}");
    }
    Ok(())
}

#[test]
fn a_registration_path_names_a_loose_secure_route_without_a_password() -> Result<(), SipError> {
    assert!(accepted("<sips:first@one.invalid;lr>")?);
    for path in [
        "<sips:first:password@one.invalid;lr>",
        "<sips:first@one.invalid>",
        "<http:first@one.invalid;lr>",
        "sips:first@one.invalid;lr",
    ] {
        assert!(!accepted(path)?, "{path}");
    }
    Ok(())
}
