use rusqlite::Connection;
use rusterisk_storage::{StorageError, Store};

#[test]
fn the_contact_table_refuses_shared_positions_and_invalid_sequences() -> Result<(), StorageError> {
    let root = tempfile::tempdir()?;
    drop(Store::open(root.path())?);
    let db = Connection::open(root.path().join("calls.sqlite3"))?;
    let insert = |position: i64, sequence: i64| {
        db.execute(
            "INSERT INTO registered_contacts VALUES ('udp','100',?1,'<sip:desk@192.0.2.10>','192.0.2.10:5060',2000,'desk',?2)",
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
            "INSERT INTO registered_contacts VALUES ('udp','100',?1,'<sip:desk@192.0.2.10>',?2,?3,'desk',7)",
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
