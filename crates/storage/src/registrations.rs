use crate::{StorageError, Store};
use std::net::SocketAddr;

/// One contact of a registered address, with its expiry in Unix milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredContact {
    pub contact: String,
    pub peer: SocketAddr,
    pub expires_at: i64,
    pub call_id: String,
    pub sequence: u32,
}

/// One contact of an address, with the username of the account that registered it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredRegistration {
    pub transport: String,
    pub address: String,
    pub username: String,
    pub contact: StoredContact,
}

impl Store {
    /// Replaces the complete contact set of an address in one transaction.
    pub fn replace_registration(
        &mut self,
        transport: &str,
        address: &str,
        username: &str,
        contacts: &[StoredContact],
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM registered_contacts WHERE transport=?1 AND address=?2",
            [transport, address],
        )?;
        for (position, contact) in (0_u32..).zip(contacts) {
            transaction.execute(
                "INSERT INTO registered_contacts
                 (transport, address, username, position, contact, peer, expires_at, call_id, sequence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                (
                    transport,
                    address,
                    username,
                    position,
                    &contact.contact,
                    contact.peer.to_string(),
                    contact.expires_at,
                    &contact.call_id,
                    contact.sequence,
                ),
            )?;
        }
        Ok(transaction.commit()?)
    }

    /// Deletes the expired contacts and returns the others in the order of their registration.
    pub fn live_contacts(&mut self, now: i64) -> Result<Vec<StoredRegistration>, StorageError> {
        self.connection.execute(
            "DELETE FROM registered_contacts WHERE expires_at <= ?1",
            [now],
        )?;
        let mut statement = self.connection.prepare(
            "SELECT transport, address, username, contact, peer, expires_at, call_id, sequence
             FROM registered_contacts ORDER BY transport, address, position",
        )?;
        let mut rows = statement.query([])?;
        let mut live = Vec::new();
        while let Some(row) = rows.next()? {
            let Ok(peer) = row.get::<_, String>(4)?.parse() else {
                continue;
            };
            live.push(StoredRegistration {
                transport: row.get(0)?,
                address: row.get(1)?,
                username: row.get(2)?,
                contact: StoredContact {
                    contact: row.get(3)?,
                    peer,
                    expires_at: row.get(5)?,
                    call_id: row.get(6)?,
                    sequence: row.get(7)?,
                },
            });
        }
        Ok(live)
    }
}
