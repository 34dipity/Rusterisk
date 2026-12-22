use super::{failure, Listener, Signaling};
use crate::storage::WorkerError;
use crate::utc_timestamps::unix_millis;
use crate::ControlError;
use rusterisk_config::Protocol;
use rusterisk_sip::{KeptContact, RegistrationUpdate};
use rusterisk_storage::{StoredContact, StoredRegistration};

const SHARE_OF_STORAGE_QUEUE: usize = 16;

pub(super) type Completion = (usize, String, Result<(), WorkerError>);

impl Listener {
    pub(super) fn saving(self, protocol: Protocol) -> Self {
        match protocol {
            Protocol::Udp => Self {
                name: self.name,
                engine: self.engine.saving_registrations(),
            },
            Protocol::Tcp | Protocol::Tls | Protocol::Ws | Protocol::Wss => self,
        }
    }
}

impl Signaling {
    pub(crate) fn with_kept_contacts(mut self, kept: Vec<StoredRegistration>) -> Self {
        self.kept_contacts = kept;
        self
    }

    pub(super) async fn restore_contacts(&mut self, now: u64) -> Result<(), ControlError> {
        let wall = unix_millis();
        let kept = std::mem::take(&mut self.kept_contacts);
        for index in 0..self.listeners.len() {
            if !matches!(self.config.transports[index].protocol, Protocol::Udp) {
                continue;
            }
            let listener = &mut self.listeners[index];
            let mut updates = Vec::<RegistrationUpdate>::new();
            for row in kept.iter().filter(|row| row.transport == listener.name) {
                let left = row.contact.expires_at.saturating_sub(wall);
                let contact = KeptContact {
                    contact: row.contact.contact.clone(),
                    peer: row.contact.peer,
                    expires: now.saturating_add(u64::try_from(left).unwrap_or(0)),
                    call_id: row.contact.call_id.clone(),
                    sequence: row.contact.sequence,
                };
                match updates.last_mut() {
                    Some(update) if update.address == row.address => update.contacts.push(contact),
                    Some(_) | None => {
                        let mut endpoints = self.config.endpoints.iter();
                        let endpoint = endpoints.find(|phone| phone.aors.contains(&row.address));
                        let mut accounts = self.config.auth.iter();
                        let account = accounts.find(|account| {
                            endpoint.is_some_and(|phone| phone.auth == account.name)
                        });
                        updates.push(RegistrationUpdate {
                            address: row.address.clone(),
                            username: account
                                .map(|account| account.username.clone())
                                .unwrap_or_default(),
                            contacts: [contact].into(),
                        });
                    }
                }
            }
            let output = listener.engine.restore_registrations(updates, now);
            self.output(index, output, now).await?;
        }
        Ok(())
    }

    pub(super) fn save_contacts(&mut self, now: u64) {
        for (index, listener) in self.listeners.iter_mut().enumerate() {
            while self.contact_writes.len() < SHARE_OF_STORAGE_QUEUE {
                let Some(update) = listener.engine.take_registration_update() else {
                    break;
                };
                let wall = unix_millis();
                let contacts = update.contacts.into_iter().map(|kept| StoredContact {
                    contact: kept.contact,
                    peer: kept.peer,
                    expires_at: wall.saturating_add_unsigned(kept.expires.saturating_sub(now)),
                    call_id: kept.call_id,
                    sequence: kept.sequence,
                });
                let address = update.address;
                let storage = self.storage.as_ref().ok_or(WorkerError::Closed);
                let queued = storage.and_then(|storage| {
                    storage.replace_contacts(&listener.name, &address, contacts.collect())
                });
                self.contact_writes.spawn(async move {
                    let result = match queued {
                        Ok(receipt) => receipt.wait().await,
                        Err(error) => Err(error),
                    };
                    (index, address, result)
                });
            }
        }
    }

    pub(super) async fn contacts_saved(
        &mut self,
        (index, address, result): Completion,
        now: u64,
    ) -> Result<(), ControlError> {
        let engine = &mut self.listeners[index].engine;
        let settled = match result {
            Ok(()) => engine.registration_saved(&address, now),
            Err(error) => {
                tracing::warn!(%error, "registration not saved");
                engine.registration_refused(&address, now)
            }
        };
        self.output(index, settled.map_err(failure)?, now).await
    }
}
