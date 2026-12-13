use super::CallLease;
use crate::{CallKey, ControlError, Controller, Effect, Runner, Signal};
use tokio::sync::{mpsc, oneshot};

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

struct Fixture {
    controller: Controller,
    runner: Runner,
    effects: mpsc::Receiver<Effect>,
    key: CallKey,
}

fn incoming() -> Result<crate::IncomingCall, ControlError> {
    super::super::number_tests::call("101", "102")
}

fn fixture() -> Result<Fixture, ControlError> {
    let config = super::super::clock_tests::configuration()?;
    let (controller, mut runner, effects) = Controller::new(config, 64);
    let key = runner.incoming_call(incoming()?, 0)??;
    Ok(Fixture {
        controller,
        runner,
        effects,
        key,
    })
}

#[tokio::test]
async fn native_setup_lifetimes_reject_stale_generations_and_close_with_control(
) -> Result<(), ControlError> {
    let Fixture {
        controller,
        runner,
        effects,
        key,
    } = fixture()?;
    let task = tokio::spawn(runner.run());
    let result: Result<CallLease, ControlError> = async {
        let lease = controller.call_lifetime(key.clone()).await?;
        assert!(!lease.is_released());
        assert!(controller.call_lifetime(key.clone()).await.is_err());
        assert!(controller
            .call_lifetime(CallKey {
                generation: key.generation + 1,
                ..key.clone()
            })
            .await
            .is_err());
        controller
            .signal(Signal::Terminated {
                key: key.clone(),
                cause: 16,
            })
            .await?;
        rusterisk_test_support::Wait::Ready
            .bounded(lease.released())
            .await
            .map_err(failure)?;
        let next = controller.incoming(incoming()?).await?;
        assert_eq!(next.id, key.id);
        assert_ne!(next.generation, key.generation);
        assert!(controller.call_lifetime(key).await.is_err());
        let replacement = controller.call_lifetime(next).await?;
        assert!(!replacement.is_released());
        assert!(lease.is_released());
        Ok(replacement)
    }
    .await;
    controller.shutdown();
    task.await.map_err(failure)??;
    drop(effects);
    assert!(result?.is_released());
    Ok(())
}

#[tokio::test]
async fn control_cleanup_closes_the_lease_before_a_pending_release_effect_is_delivered(
) -> Result<(), ControlError> {
    let mut fixture = fixture()?;
    let (lifetime, receiver) = mpsc::channel(1);
    let (reply, receipt) = oneshot::channel();
    fixture
        .runner
        .claim_call_lifetime(fixture.key.clone(), receiver, reply);
    receipt.await.map_err(failure)??;
    let lease = CallLease { lifetime };
    while fixture
        .runner
        .effect_sender()?
        .try_send(Effect::Gate {
            key: fixture.key.clone(),
            gate: rusterisk_core::AudioGate::Closed,
            generated_audio_gate: rusterisk_core::AudioGate::Closed,
        })
        .is_ok()
    {}
    fixture.runner.apply_signal(
        Signal::Terminated {
            key: fixture.key.clone(),
            cause: 16,
        },
        1,
    )?;
    assert!(lease.is_released());
    assert!(fixture
        .runner
        .pending_effects
        .iter()
        .any(|effect| matches!(effect, Effect::Release { key } if *key == fixture.key)));
    drop(fixture.effects);
    Ok(())
}
