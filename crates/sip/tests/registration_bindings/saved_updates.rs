use super::{contacts, presence, response, Registrar};
use rusterisk_config::Config;
use rusterisk_core::ContactPresence;
use rusterisk_sip::{PreparedEngineConfiguration, RegistrationUpdate, SipError};

const FIRST: &str = "Contact: <sip:first@one.invalid>;expires=10;q=0.5\r\n";
const PHONE: &str = "127.0.0.1:5061";

fn saving() -> Result<Registrar, SipError> {
    Registrar::new(false).map(save)
}

fn save(Registrar { engine, serial }: Registrar) -> Registrar {
    Registrar {
        engine: engine.saving_registrations(),
        serial,
    }
}

fn taken(registrar: &mut Registrar) -> Result<RegistrationUpdate, SipError> {
    let update = registrar.engine.take_registration_update();
    update.ok_or(SipError::InvalidPacket)
}

fn kept(address: &str, contacts: &[(&str, u64)]) -> Result<RegistrationUpdate, SipError> {
    let mut registrar = saving()?;
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    let mut update = taken(&mut registrar)?;
    let contacts = contacts.iter().map(|(contact, expires)| {
        let mut kept = update.contacts[0].clone();
        kept.contact = (*contact).into();
        kept.expires = *expires;
        kept.call_id = "kept-call".into();
        kept.sequence = 20;
        kept
    });
    update.contacts = contacts.collect();
    update.address = address.into();
    Ok(update)
}

fn publish(registrar: &mut Registrar, config: Config) -> Result<(), SipError> {
    let prepared = PreparedEngineConfiguration::prepare(config);
    let prepared = prepared.map_err(|_| SipError::Unsupported)?;
    registrar.engine.publish_configuration(prepared);
    Ok(())
}

const SUCCESSORS: [[&str; 3]; 3] = [
    ["successor", "device", "sample"],
    ["phone", "successor", "sample"],
    ["phone", "device", "changed"],
];

fn successor([name, username, password]: [&str; 3]) -> Result<Config, SipError> {
    let mut config = super::registration(2, false)?;
    config.endpoints[0].name = name.into();
    config.auth = super::profiles::phone(name, "credential", "phone", username, password)?.auth;
    Ok(config)
}

#[test]
fn contacts_of_a_former_account_stay_away_after_a_restart() -> Result<(), SipError> {
    for account in SUCCESSORS {
        let former = kept("phone", &[("<sip:first@one.invalid>;q=0.500", 5000)])?;
        let mut registrar = Registrar::from_config(successor(account)?);
        let restored = registrar.engine.restore_registrations([former].into(), 0);
        assert!(restored.events.is_empty());
        assert_eq!(registrar.engine.registered_peer(account[0], 10), None);
    }
    Ok(())
}

#[test]
fn a_new_account_never_adopts_the_contact_of_a_former_one() -> Result<(), SipError> {
    let mut registrar = saving()?;
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    registrar.engine.registration_saved("phone", 10)?;
    publish(&mut registrar, successor(SUCCESSORS[0])?)?;
    let second = "Contact: <sip:second@two.invalid>;expires=10;q=0.1\r\n";
    registrar.request(PHONE.parse()?, "phone", second, None, 20)?;
    let update = taken(&mut registrar)?;
    assert_eq!(update.contacts.len(), 2);
    let mut registrar = Registrar::from_config(successor(SUCCESSORS[0])?);
    registrar.engine.restore_registrations([update].into(), 30);
    let query = registrar.request(PHONE.parse()?, "phone", "", None, 30)?;
    let expected = [("sip:second@two.invalid".into(), 10)];
    assert_eq!(contacts(&query)?, expected);
    Ok(())
}

#[test]
fn restored_contacts_keep_their_deadline_and_sequence() -> Result<(), SipError> {
    let mut registrar = saving()?;
    let update = kept("phone", &[("<sip:first@one.invalid>;q=0.500", 5000)])?;
    let restored = registrar.engine.restore_registrations([update].into(), 0);
    presence(&restored, ContactPresence::Present);
    let peer = registrar.engine.registered_peer("phone", 10);
    assert_eq!(peer, Some(PHONE.parse()?));
    let identity = ("kept-call", 19);
    let stale = registrar.request_identity(PHONE.parse()?, "phone", FIRST, identity, 20)?;
    assert_eq!(stale.datagrams.len(), 1);
    assert_eq!(response(&stale)?.status_code.code(), 500);
    presence(&registrar.engine.tick(5000)?, ContactPresence::Absent);
    Ok(())
}

#[test]
fn unusable_kept_contacts_stay_away_after_a_restart() -> Result<(), SipError> {
    let mut registrar = saving()?;
    let phone = [
        ("<sip:oldest@one.invalid>;q=0.500", 9000),
        ("<sip:older@one.invalid>;q=0.500", 9000),
        ("not a contact", 9000),
        ("<sip:expired@one.invalid>;q=0.500", 100),
        ("<sip:newest@one.invalid>;q=0.500", 900_000),
    ];
    let updates = [
        kept("phone", &phone)?,
        kept("removed", &[("<sip:gone@one.invalid>;q=0.500", 9000)])?,
    ];
    registrar.engine.restore_registrations(updates.into(), 100);
    let query = registrar.request(PHONE.parse()?, "phone", "", None, 100)?;
    assert_eq!(
        contacts(&query)?,
        [
            ("sip:older@one.invalid".into(), 9),
            ("sip:newest@one.invalid".into(), 60)
        ]
    );
    Ok(())
}

#[test]
fn held_changes_count_toward_the_shared_contact_limit() -> Result<(), SipError> {
    let mut registrar = Registrar::many_addresses().map(save)?;
    let devices = (0..16).map(|index| format!("<sip:device{index}@example.net>"));
    let full = format!("Contact: {}\r\n", devices.collect::<Vec<_>>().join(","));
    for index in 0..8 {
        let address = format!("address{index}");
        let held = registrar.request(PHONE.parse()?, &address, &full, None, index * 10)?;
        assert_eq!(held.datagrams.len(), 0);
    }
    let refused = registrar.request(PHONE.parse()?, "address8", FIRST, None, 100)?;
    assert_eq!(refused.datagrams.len(), 1);
    assert_eq!(response(&refused)?.status_code.code(), 503);
    registrar.engine.registration_saved("address0", 110)?;
    let refreshed = registrar.request(PHONE.parse()?, "address0", &full, None, 120)?;
    assert_eq!(refreshed.datagrams.len(), 0);
    Ok(())
}

#[test]
fn an_expired_contact_leaves_no_room_beside_a_held_change() -> Result<(), SipError> {
    let mut registrar = Registrar::many_addresses().map(save)?;
    let short = "Contact: <sip:device0@example.net>;expires=60\r\n";
    registrar.request(PHONE.parse()?, "address0", short, None, 0)?;
    registrar.engine.registration_saved("address0", 1)?;
    let devices = (0..16).map(|index| format!("<sip:device{index}@example.net>"));
    let full = format!("Contact: {}\r\n", devices.collect::<Vec<_>>().join(","));
    for index in 0..8 {
        let address = format!("address{index}");
        registrar.request(PHONE.parse()?, &address, &full, None, 100 + index * 10)?;
        if index > 0 {
            registrar.engine.registration_saved(&address, 200)?;
        }
    }
    let refused = registrar.request(PHONE.parse()?, "address8", FIRST, None, 70_000)?;
    assert_eq!(refused.datagrams.len(), 1);
    assert_eq!(response(&refused)?.status_code.code(), 503);
    Ok(())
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

#[test]
fn the_server_takes_each_held_change_once() -> Result<(), SipError> {
    let mut registrar = saving()?;
    assert!(registrar.engine.take_registration_update().is_none());
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    let update = taken(&mut registrar)?;
    assert_eq!(update.address, "phone");
    assert_eq!(update.contacts.len(), 1);
    let kept = &update.contacts[0];
    assert_eq!(kept.contact, "<sip:first@one.invalid>;q=0.500");
    assert_eq!(kept.peer, PHONE.parse()?);
    assert_eq!(kept.expires, 10_001);
    assert_eq!((kept.call_id.as_str(), kept.sequence), ("binding-set-1", 2));
    assert_eq!(registrar.engine.take_registration_update(), None);
    Ok(())
}

#[test]
fn a_saved_change_takes_effect_and_answers_once() -> Result<(), SipError> {
    let mut registrar = saving()?;
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    registrar.serial = 0;
    let repeated = registrar.request(PHONE.parse()?, "phone", FIRST, None, 5)?;
    assert_eq!(repeated.datagrams.len(), 0);
    registrar.request(PHONE.parse()?, "backup", FIRST, None, 10)?;
    let backup = registrar.engine.registration_saved("backup", 20)?;
    presence(&backup, ContactPresence::Present);
    let phone = registrar.engine.registration_saved("phone", 30)?;
    assert!(phone.events.is_empty());
    let expected = [("sip:first@one.invalid".into(), 10)];
    assert_eq!(contacts(&phone)?, expected);
    assert_eq!(contacts(&backup)?, expected);
    registrar.serial = 0;
    let repeated = registrar.request(PHONE.parse()?, "phone", FIRST, None, 40)?;
    assert_eq!(repeated.datagrams[0].bytes, phone.datagrams[0].bytes);
    let settled = registrar.engine.registration_saved("phone", 50)?;
    assert_eq!(settled.datagrams.len(), 0);
    Ok(())
}

#[test]
fn a_late_save_answers_with_the_time_that_is_left() -> Result<(), SipError> {
    let mut registrar = saving()?;
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    let saved = registrar.engine.registration_saved("phone", 4001)?;
    assert_eq!(contacts(&saved)?, [("sip:first@one.invalid".into(), 6)]);
    registrar.request(PHONE.parse()?, "backup", FIRST, None, 5000)?;
    let expired = registrar.engine.registration_saved("backup", 16_000)?;
    assert!(contacts(&expired)?.is_empty());
    assert_eq!(registrar.engine.registered_peer("phone", 16_000), None);
    Ok(())
}

#[test]
fn a_save_never_serves_an_account_that_lost_its_address() -> Result<(), SipError> {
    for account in SUCCESSORS {
        let mut registrar = saving()?;
        registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
        publish(&mut registrar, successor(account)?)?;
        let refused = registrar.engine.registration_saved("phone", 10)?;
        assert_eq!(response(&refused)?.status_code.code(), 403);
        assert!(refused.events.is_empty());
        assert_eq!(registrar.engine.registered_peer(account[0], 20), None);
    }
    Ok(())
}

#[test]
fn a_change_that_cannot_be_saved_keeps_the_earlier_contacts() -> Result<(), SipError> {
    let mut registrar = saving()?;
    registrar.request(PHONE.parse()?, "phone", FIRST, None, 0)?;
    registrar.engine.registration_saved("phone", 10)?;
    registrar.request(PHONE.parse()?, "phone", "Contact: *\r\n", Some(0), 20)?;
    let refused = registrar.engine.registration_refused("phone", 30)?;
    assert!(refused.events.is_empty());
    assert_eq!(response(&refused)?.status_code.code(), 500);
    let peer = registrar.engine.registered_peer("phone", 40);
    assert_eq!(peer, Some(PHONE.parse()?));
    registrar.request(PHONE.parse()?, "phone", "Contact: *\r\n", Some(0), 50)?;
    let removed = registrar.engine.registration_saved("phone", 60)?;
    presence(&removed, ContactPresence::Absent);
    assert_eq!(registrar.engine.registered_peer("phone", 70), None);
    Ok(())
}
