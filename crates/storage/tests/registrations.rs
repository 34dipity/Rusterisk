use rusqlite::Connection;
use rusterisk_storage::{StorageError, Store, StoredContact};
use std::net::{Ipv4Addr, SocketAddr};

fn contact(user: &str) -> StoredContact {
    StoredContact {
        contact: format!("<sip:{user}@192.0.2.10:5062>;q=0.500"),
        peer: SocketAddr::from((Ipv4Addr::new(192, 0, 2, 10), 5062)),
        expires_at: 2_000,
        call_id: format!("{user}-registration"),
        sequence: 7,
    }
}

#[test]
fn a_replaced_contact_set_returns_in_order_after_the_store_reopens() -> Result<(), StorageError> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(root.path())?;
    let kept = [contact("desk"), contact("cell")];
    store.replace_registration("udp", "100", "device", &[contact("earlier")])?;
    store.replace_registration("udp", "100", "device", &kept)?;
    store.replace_registration("udp", "200", "device", &[contact("removed")])?;
    store.replace_registration("udp", "200", "device", &[])?;
    drop(store);
    let found: Vec<_> = Store::open(root.path())?
        .live_contacts(1_000)?
        .into_iter()
        .map(|row| (row.transport, row.address, row.contact))
        .collect();
    let expected = kept.map(|contact| ("udp".to_owned(), "100".to_owned(), contact));
    assert_eq!(found, expected);
    Ok(())
}

#[test]
fn each_contact_keeps_the_account_that_registered_it_last() -> Result<(), StorageError> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(root.path())?;
    store.replace_registration("udp", "100", "former", &[contact("desk")])?;
    store.replace_registration("udp", "100", "device", &[contact("desk")])?;
    let db = Connection::open(root.path().join("calls.sqlite3"))?;
    let account = db.query_row("SELECT account FROM registered_contacts", [], |row| {
        row.get::<_, String>(0)
    });
    assert_eq!(account.ok().as_deref(), Some("device"));
    Ok(())
}

#[test]
fn a_failed_replacement_keeps_the_earlier_contact_set() -> Result<(), StorageError> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(root.path())?;
    store.replace_registration("udp", "100", "device", &[contact("desk")])?;
    let db = Connection::open(root.path().join("calls.sqlite3"))?;
    db.execute_batch(
        "CREATE TRIGGER refuse BEFORE INSERT ON registered_contacts WHEN NEW.position = 1
         BEGIN SELECT RAISE(ABORT, 'refused'); END",
    )?;
    let update = [contact("cell"), contact("tablet")];
    assert!(store
        .replace_registration("udp", "100", "device", &update)
        .is_err());
    let left = store.live_contacts(1_000)?;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].contact, contact("desk"));
    Ok(())
}

#[test]
fn the_contact_table_refuses_shared_positions_and_invalid_sequences() -> Result<(), StorageError> {
    let root = tempfile::tempdir()?;
    drop(Store::open(root.path())?);
    let db = Connection::open(root.path().join("calls.sqlite3"))?;
    let insert = |position: i64, sequence: i64| {
        db.execute(
            "INSERT INTO registered_contacts VALUES ('udp','100','device',?1,'<sip:desk@192.0.2.10>','192.0.2.10:5060',2000,'desk',?2)",
            (position, sequence),
        )
    };
    assert_eq!(insert(0, 7)?, 1);
    for (position, sequence) in [(0, 8), (-1, 7), (1, -1), (1, 1 << 32)] {
        assert!(insert(position, sequence).is_err());
    }
    Ok(())
}

#[test]
fn reading_contacts_deletes_the_expired_and_skips_the_unreadable() -> Result<(), StorageError> {
    let root = tempfile::tempdir()?;
    let mut store = Store::open(root.path())?;
    let db = Connection::open(root.path().join("calls.sqlite3"))?;
    for (position, peer, expires_at) in [
        (0, "192.0.2.10:5060", 2_000),
        (1, "192.0.2.10:5060", 2_001),
        (2, "phone.example:5060", 9_000),
    ] {
        db.execute(
            "INSERT INTO registered_contacts VALUES ('udp','100','device',?1,'<sip:desk@192.0.2.10>',?2,?3,'desk',7)",
            (position, peer, expires_at),
        )?;
    }
    assert_eq!(store.live_contacts(2_000)?.len(), 1);
    let first = db.query_row("SELECT min(position) FROM registered_contacts", [], |row| {
        row.get::<_, u32>(0)
    })?;
    assert_eq!(first, 1);
    Ok(())
}
