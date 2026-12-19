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
