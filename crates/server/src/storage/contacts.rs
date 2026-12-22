use super::{receive, Command, StoragePort, WorkerError};
use rusterisk_storage::{StorageError, StoredContact, StoredRegistration};
use tokio::sync::oneshot;

#[must_use]
pub struct ContactsReceipt {
    response: oneshot::Receiver<Result<(), StorageError>>,
}

impl ContactsReceipt {
    pub async fn wait(self) -> Result<(), WorkerError> {
        receive(self.response).await
    }
}

impl StoragePort {
    /// Queues the complete contact set of an address, which replaces the stored one.
    pub fn replace_contacts(
        &self,
        transport: &str,
        address: &str,
        contacts: Vec<StoredContact>,
    ) -> Result<ContactsReceipt, WorkerError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ReplaceContacts {
            transport: transport.into(),
            address: address.into(),
            contacts,
            reply,
        })?;
        Ok(ContactsReceipt { response })
    }

    /// Deletes the contacts that expired by `now` in Unix milliseconds and returns the others.
    pub async fn live_contacts(&self, now: i64) -> Result<Vec<StoredRegistration>, WorkerError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::LiveContacts { now, reply })?;
        receive(response).await
    }
}
