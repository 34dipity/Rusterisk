use rusterisk_api::ChannelId;
use rusterisk_server::storage::{CallOutcome, StorageWorker, WorkerError};
use rusterisk_storage::StoredContact;

fn id(value: &str) -> Result<ChannelId, WorkerError> {
    ChannelId::try_from(value.to_owned()).map_err(|_| WorkerError::Invalid)
}

#[tokio::test]
async fn owned_storage_commands_survive_restart_and_close_with_live_client_handles(
) -> Result<(), WorkerError> {
    let directory = tempfile::tempdir().map_err(WorkerError::from)?;
    let (port, worker) = StorageWorker::start(directory.path().to_owned()).await?;
    port.start_call(id("complete")?, "start").await?;
    port.finish_call(id("complete")?, CallOutcome::Completed, "end")
        .await?;
    port.start_call(id("interrupted")?, "start").await?;
    assert_eq!(
        port.call_outcome(id("complete")?).await?,
        CallOutcome::Completed
    );
    assert_eq!(
        port.call_outcome(id("interrupted")?).await?,
        CallOutcome::Active
    );
    worker.close().await?;
    assert!(matches!(
        port.call_outcome(id("complete")?).await,
        Err(WorkerError::Closed)
    ));
    let (restarted, worker) = StorageWorker::start(directory.path().to_owned()).await?;
    assert_eq!(
        restarted.call_outcome(id("complete")?).await?,
        CallOutcome::Completed
    );
    assert_eq!(
        restarted.call_outcome(id("interrupted")?).await?,
        CallOutcome::Interrupted
    );
    worker.close().await?;
    Ok(())
}

#[tokio::test]
async fn replaced_contacts_return_from_the_next_worker_until_they_expire() -> Result<(), WorkerError>
{
    let contact = |name: &str, expires_at| StoredContact {
        contact: format!("<sip:{name}@one.invalid>;q=0.500"),
        peer: ([127, 0, 0, 1], 5060).into(),
        expires_at,
        call_id: "registration".into(),
        sequence: 7,
    };
    let directory = tempfile::tempdir().map_err(WorkerError::from)?;
    let (port, worker) = StorageWorker::start(directory.path().to_owned()).await?;
    let earlier = [("former".into(), contact("earlier", 900))].into();
    let earlier = port.replace_contacts("udp", "phone", earlier)?;
    earlier.wait().await?;
    let current = [
        ("former".into(), contact("short", 100)),
        ("device".into(), contact("long", 900)),
    ];
    let current = port.replace_contacts("udp", "phone", current.into())?;
    current.wait().await?;
    worker.close().await?;
    let (port, worker) = StorageWorker::start(directory.path().to_owned()).await?;
    let live = port.live_contacts(100).await?;
    worker.close().await?;
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].transport, "udp");
    assert_eq!(live[0].address, "phone");
    assert_eq!(live[0].account, "device");
    assert_eq!(live[0].contact, contact("long", 900));
    Ok(())
}

#[tokio::test]
async fn startup_errors_and_invalid_commands_do_not_strand_the_worker() -> Result<(), WorkerError> {
    let directory = tempfile::tempdir().map_err(WorkerError::from)?;
    let file = directory.path().join("file");
    std::fs::write(&file, "occupied").map_err(WorkerError::from)?;
    assert!(matches!(
        StorageWorker::start(file).await,
        Err(WorkerError::Storage(_))
    ));
    let (port, worker) = StorageWorker::start(directory.path().join("store")).await?;
    assert!(matches!(
        port.start_call(id("invalid")?, &"x".repeat(65)).await,
        Err(WorkerError::Invalid)
    ));
    port.start_call(id("kept")?, "start").await?;
    assert!(matches!(
        port.finish_call(id("kept")?, CallOutcome::Active, "end")
            .await,
        Err(WorkerError::Invalid)
    ));
    assert_eq!(port.call_outcome(id("kept")?).await?, CallOutcome::Active);
    assert!(port.recordings().await?.is_empty());
    worker.close().await?;
    Ok(())
}
