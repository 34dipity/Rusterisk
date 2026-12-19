use rusterisk_sip::{
    parse_registration_contacts, ContactError, RegistrationContact, RegistrationContacts,
};

const ADDRESS: &str = "sip:phone@one.invalid";

fn first(source: &str) -> Result<RegistrationContact, ContactError> {
    match parse_registration_contacts([source], None)? {
        RegistrationContacts::Bindings(contacts) => contacts
            .as_slice()
            .first()
            .cloned()
            .ok_or(ContactError::Invalid),
        RegistrationContacts::Query | RegistrationContacts::RemoveAll => Err(ContactError::Invalid),
    }
}

fn refusal(source: &str) -> Option<ContactError> {
    first(source).err()
}

#[test]
fn a_contact_header_can_fill_one_message() {
    let padded = |length| format!("{:<length$}", format!("<{ADDRESS}>"));
    assert_eq!(refusal(&padded(16384)), None);
    assert_eq!(refusal(&padded(16385)), Some(ContactError::Capacity));
}

#[test]
fn a_contact_address_can_have_2048_octets() {
    let address = |length| format!("<{:a<length$}>", format!("{ADDRESS};extension="));
    assert_eq!(refusal(&address(2048)), None);
    assert_eq!(refusal(&address(2049)), Some(ContactError::Capacity));
}

#[test]
fn a_contact_address_can_have_32_parameters_and_16_headers() {
    let list = |count: usize| {
        (0..count)
            .map(|index| format!("name{index}=value"))
            .collect::<Vec<_>>()
    };
    let parameters = |count| format!("<{ADDRESS};{}>", list(count).join(";"));
    let headers = |count| format!("<{ADDRESS}?{}>", list(count).join("&"));
    for (accepted, refused) in [(parameters(32), parameters(33)), (headers(16), headers(17))] {
        assert_eq!(refusal(&accepted), None);
        assert_eq!(refusal(&refused), Some(ContactError::Capacity));
    }
}

#[test]
fn a_phone_registers_a_sip_address_without_a_password() {
    for address in ["sip:phone:secret@one.invalid", "tel:+12125550123"] {
        assert_eq!(
            refusal(&format!("<{address}>")),
            Some(ContactError::Unsupported),
            "{address}"
        );
    }
}

#[test]
fn a_contact_keeps_its_address_beside_an_unknown_parameter() -> Result<(), ContactError> {
    for parameter in [
        "+sip.instance=\"<urn:uuid:00000000-0000-1000-8000-000A95A0E128>\"",
        "reg-id=1",
        "received=[2001:db8::1]:5060",
        "extension=\"\"",
        "extension=\"a \\\"quoted\\\" value\"",
        "extension",
    ] {
        let contact = first(&format!("<{ADDRESS}>;{parameter};expires=30"))?;
        assert_eq!(contact.source_uri(), ADDRESS, "{parameter}");
        assert_eq!(contact.expires(), Some(30), "{parameter}");
    }
    Ok(())
}

#[test]
fn a_contact_parameter_needs_a_token_name_and_a_whole_value() {
    for parameter in [
        "=value",
        "ext[ension=value",
        "extension=",
        "extension=a(b",
        "extension=\"a\"b",
        "extension=\"a\" \"b\"",
    ] {
        assert_eq!(
            refusal(&format!("<{ADDRESS}>;{parameter}")),
            Some(ContactError::Invalid),
            "{parameter}"
        );
    }
}

#[test]
fn a_contact_address_refuses_ambiguous_parts() {
    for address in [
        "sip:phone@one%2einvalid",
        "sip:@one.invalid",
        "sip:a@b@one.invalid",
        "sip:phone@one.invalid;",
        "sip:phone@one.invalid;;lr",
        "sip:phone@one.invalid;=value",
        "sip:phone@one.invalid;name=",
        "sip:phone@one.invalid;name=1;NAME=2",
        "sip:phone@one.invalid;name;n%61me",
        "sip:phone%@one.invalid",
        "sip:phone%4@one.invalid",
        "sip:phone%g1@one.invalid",
        "sip:phone%1g@one.invalid",
    ] {
        assert_eq!(
            refusal(&format!("<{address}>")),
            Some(ContactError::Invalid),
            "{address}"
        );
    }
    assert_eq!(refusal("<sip:%70hone@one.invalid;name=1;other>"), None);
}

#[test]
fn a_refused_contact_states_its_reason() {
    for (error, reason) in [
        (ContactError::Invalid, "Invalid registration contacts"),
        (
            ContactError::Unsupported,
            "Unsupported registration contact",
        ),
        (
            ContactError::Capacity,
            "Registration contact capacity exceeded",
        ),
    ] {
        assert_eq!(error.to_string(), reason);
    }
}

#[test]
fn a_shown_contact_names_its_limits_and_hides_its_address() -> Result<(), ContactError> {
    let shown = format!("{:?}", first(&format!("<{ADDRESS}>;expires=30;q=0.5"))?);
    assert!(shown.contains("expires: Some(30)"), "{shown}");
    assert!(shown.contains("preference: 500"), "{shown}");
    assert!(!shown.contains("phone"), "{shown}");
    Ok(())
}
