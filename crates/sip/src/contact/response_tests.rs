use super::{parse_response_contacts, ContactError};

const OWN: &str = "<sip:line@127.0.0.1:5068>;expires=45";

fn counted(other: &str) -> Result<usize, ContactError> {
    let values = format!("<{other}>, {OWN}");
    Ok(parse_response_contacts([values.as_str()], None)?
        .as_slice()
        .len())
}

#[test]
fn only_a_complete_uri_scheme_lets_a_contact_be_passed_over() -> Result<(), ContactError> {
    for other in ["tel:1", "h323:line", "a+b-c.d:line"] {
        assert_eq!(counted(other)?, 1, "{other}");
    }
    for other in [
        "line",
        ":line",
        "tel:",
        "1tel:line",
        "+tel:line",
        "te_l:line",
    ] {
        assert_eq!(counted(other), Err(ContactError::Invalid), "{other}");
    }
    Ok(())
}
