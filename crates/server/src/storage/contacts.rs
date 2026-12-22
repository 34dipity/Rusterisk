use super::{receive, Command, StoragePort, WorkerError};
use rusterisk_storage::{StorageError, StoredContact, StoredRegistration};
use tokio::sync::oneshot;

#[must_use]
pub struct ContactsReceipt {
    response: oneshot::Receiver<Result<(), StorageError>>,
}

impl ContactsReceipt {
    /// Waits without a time limit, because a commit can still succeed after one.
    pub async fn wait(self) -> Result<(), WorkerError> {
        self.response
            .await
            .map_err(|_| WorkerError::Closed)?
            .map_err(WorkerError::Storage)
    }
}

impl StoragePort {
    /// Queues the complete contact set of an address, which replaces the stored one.
    pub fn replace_registration(
        &self,
        transport: &str,
        address: &str,
        username: &str,
        contacts: Vec<StoredContact>,
    ) -> Result<ContactsReceipt, WorkerError> {
        let (reply, response) = oneshot::channel();
        self.send(Command::ReplaceRegistration {
            transport: transport.into(),
            address: address.into(),
            username: username.into(),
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

#[cfg(test)]
mod tests {
    use super::ContactsReceipt;
    use std::time::Duration;
    use tokio::sync::oneshot;

    #[tokio::test(start_paused = true)]
    async fn a_slow_commit_reports_its_own_outcome() {
        let (reply, response) = oneshot::channel();
        let commit = async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            reply.send(Ok(()))
        };
        let (saved, sent) = tokio::join!(ContactsReceipt { response }.wait(), commit);
        assert!(saved.is_ok());
        assert!(sent.is_ok());
    }
}
