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
