use super::{
    failure, id, silent, CallKey, ControlError, MediaOwner, MediaTaskKind, MediaTasks, Queued,
    Signaling, Silent,
};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Readiness {
    Completed,
    Live,
}

#[tokio::test(flavor = "current_thread")]
async fn completed_playbacks_are_reaped_before_admission() -> Result<(), ControlError> {
    fixture(Readiness::Completed).await
}

#[tokio::test(flavor = "current_thread")]
async fn live_playbacks_fill_the_actor_capacity() -> Result<(), ControlError> {
    fixture(Readiness::Live).await
}

async fn fixture(readiness: Readiness) -> Result<(), ControlError> {
    silent(async |fixture: &mut Silent| {
        let (release, _) = watch::channel(false);
        let handles = fill_jobs(&mut fixture.signaling, readiness, &release).await?;
        fixture.turn(super::playback()?).await?;
        assert_eq!(fixture.signaling.playbacks.len(), 64);
        match readiness {
            Readiness::Completed => assert_eq!(fixture.queued(), Some(Queued::Reservation)),
            Readiness::Live => {
                assert_eq!(fixture.queued(), None);
                assert!(handles.iter().all(|handle| !handle.is_finished()));
            }
        }
        release.send_replace(true);
        fixture.signaling.playbacks.shutdown().await;
        Ok(())
    })
    .await
}

async fn fill_jobs(
    signaling: &mut Signaling,
    readiness: Readiness,
    release: &watch::Sender<bool>,
) -> Result<Vec<AbortHandle>, ControlError> {
    let (entered, mut entries) = mpsc::channel(64);
    let mut handles = Vec::with_capacity(64);
    for index in 0..64 {
        let generation = 1000 + index;
        let mut tasks = MediaTasks::new(generation);
        let token = tasks.reserve(MediaTaskKind::Playback)?;
        tasks.start(token)?;
        let owner = MediaOwner::Channel(CallKey {
            id: id(&format!("retired-{index}"))?,
            generation,
        });
        let entered = entered.clone();
        let mut released = release.subscribe();
        handles.push(signaling.playbacks.spawn(async move {
            let result = async {
                entered.try_send(()).map_err(failure)?;
                if readiness == Readiness::Live {
                    released
                        .wait_for(|release| *release)
                        .await
                        .map_err(failure)?;
                }
                Ok(())
            }
            .await;
            (owner, token, result)
        }));
    }
    drop(entered);
    for _ in 0..64 {
        entries.recv().await.ok_or(ControlError::Capacity)?;
    }
    assert_eq!(signaling.playbacks.len(), 64);
    for handle in &handles {
        assert_eq!(handle.is_finished(), readiness == Readiness::Completed);
    }
    Ok(handles)
}
