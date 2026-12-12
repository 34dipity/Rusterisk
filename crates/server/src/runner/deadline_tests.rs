use super::{clock_tests::configuration, Request};
use crate::{
    ControlError, Controller, Credentials, Effect, IncomingCall, IncomingTarget, Milestone, Signal,
};
use rusterisk_api::{
    calls::{CallId, CallRequest, MediaRequest},
    ChannelId,
};
use rusterisk_core::Wake;
use std::{future::Future, pin::Pin, time::Duration};
use tokio::{sync::oneshot, time::Instant};

const OFFSET: Duration = Duration::from_millis(37);

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn credentials() -> Result<Credentials, ControlError> {
    Credentials::new("app".into(), "test".into())
}

async fn progress<F>(serving: &mut Pin<&mut F>) -> Result<(), ControlError>
where
    F: Future<Output = Result<(), ControlError>>,
{
    for _ in 0..16 {
        tokio::select! {
            biased;
            served = &mut *serving => return Err(failure(format!("the runner stopped: {served:?}"))),
            () = tokio::task::yield_now() => {}
        }
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_idle_runner_takes_no_turn_for_an_hour() -> Result<(), ControlError> {
    let (_controller, mut runner, _effects) = Controller::new(configuration()?, 4);
    let mut polls = 0_u32;
    {
        let mut serving = std::pin::pin!(runner.serve());
        let counted = std::future::poll_fn(|context| {
            polls += 1;
            serving.as_mut().poll(context)
        });
        tokio::select! {
            biased;
            () = tokio::time::sleep(Duration::from_secs(3600)) => {}
            served = counted => return Err(failure(format!("the idle runner stopped: {served:?}"))),
        }
    }
    assert_eq!(polls, 1, "an idle runner woke without an event");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_originate_timeout_fires_at_its_instant() -> Result<(), ControlError> {
    let (controller, runner, mut effects) = Controller::new(configuration()?, 4);
    let task = tokio::spawn(runner.run());
    tokio::time::sleep(OFFSET).await;
    let begun = Instant::now();
    controller
        .request_call(
            credentials()?,
            CallId::try_from("timed".to_owned())?,
            super::CallCommand::Originate(CallRequest {
                from: "101".into(),
                number: "102".into(),
            }),
        )
        .await?;
    let Some(Effect::Start { key, .. }) = effects.recv().await else {
        return Err(ControlError::Invalid("Expected the call to start"));
    };
    let released = rusterisk_test_support::Wait::Ready
        .bounded(effects.recv())
        .await;
    let waited = begun.elapsed();
    controller.shutdown();
    task.await.map_err(failure)??;
    assert!(matches!(released, Ok(Some(Effect::Release { key: ended })) if ended == key));
    assert_eq!(waited, Duration::from_secs(1));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn the_app_wait_starts_when_the_call_arrives() -> Result<(), ControlError> {
    let (controller, runner, mut effects) = Controller::new(configuration()?, 4);
    let task = tokio::spawn(runner.run());
    let _events = controller.app_events(credentials()?).await?;
    tokio::time::sleep(OFFSET).await;
    let begun = Instant::now();
    controller.incoming(waiting_call()?).await?;
    let first = rusterisk_test_support::Wait::Scenario
        .bounded(effects.recv())
        .await;
    let waited = begun.elapsed();
    controller.shutdown();
    task.await.map_err(failure)??;
    assert!(matches!(first,Ok(Some(Effect::Start{endpoint,..})) if endpoint.ends_with("102")));
    assert_eq!(waited, Duration::from_secs(5));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn dropping_an_app_rings_the_fallback_without_a_free_request_slot_or_a_timer(
) -> Result<(), ControlError> {
    let (controller, mut runner, mut effects) = Controller::new(configuration()?, 4);
    {
        let mut serving = std::pin::pin!(runner.serve());
        let subscription = tokio::select! {
            biased;
            subscription = controller.app_events(credentials()?) => subscription?,
            served = &mut serving => return Err(failure(format!("the runner stopped: {served:?}"))),
        };
        tokio::select! {
            call=controller.incoming(waiting_call()?)=>{call?;}
            served=&mut serving =>return Err(failure(format!("Runner stopped: {served:?}"))),
        }
        let filler = || -> Result<Request, ControlError> {
            Ok(Request::Authorize {
                credentials: credentials()?,
                origin: None,
                read_only: true,
                reply: oneshot::channel().0,
            })
        };
        while controller.requests.try_send(filler()?).is_ok() {}
        drop(subscription);
        progress(&mut serving).await?;
    }
    assert!(
        matches!(effects.try_recv(),Ok(Effect::Start{endpoint,..}) if endpoint.ends_with("102"))
    );
    Ok(())
}

async fn abandoned<F: Future>(request: F) {
    let mut request = std::pin::pin!(request);
    let pending = std::future::poll_fn(|context| {
        std::task::Poll::Ready(request.as_mut().poll(context).is_pending())
    })
    .await;
    assert!(pending, "the request ended before its requester left");
}

fn waiting_call() -> Result<IncomingCall, ControlError> {
    Ok(IncomingCall {
        id: ChannelId::try_from("parked".to_owned())?,
        endpoint: "101".into(),
        caller: "100".into(),
        context: "101".into(),
        extension: "200".into(),
        target: IncomingTarget::Dialplan,
    })
}

#[tokio::test(start_paused = true)]
async fn an_abandoned_request_wakes_the_runner() -> Result<(), ControlError> {
    let (controller, mut runner, _effects) = Controller::new(configuration()?, 4);
    abandoned(controller.incoming(waiting_call()?)).await;
    assert!(runner.closed.try_recv().is_ok());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_dropped_app_starts_the_fallback_without_another_event_or_a_timer(
) -> Result<(), ControlError> {
    let (controller, mut runner, mut effects) = Controller::new(configuration()?, 4);
    {
        let mut serving = std::pin::pin!(runner.serve());
        let subscription = tokio::select! {
            biased;
            subscription = controller.app_events(credentials()?) => subscription?,
            served = &mut serving => return Err(failure(format!("the runner stopped: {served:?}"))),
        };
        tokio::select! {
            call=controller.incoming(waiting_call()?)=>{call?;}
            served=&mut serving => return Err(failure(format!("Runner stopped: {served:?}"))),
        }
        progress(&mut serving).await?;
        drop(subscription);
        progress(&mut serving).await?;
    }
    assert!(
        matches!(effects.try_recv(),Ok(Effect::Start{endpoint,..}) if endpoint.ends_with("102"))
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_runner_with_an_app_and_a_connected_call_takes_no_turn_for_an_hour(
) -> Result<(), ControlError> {
    let (controller, mut runner, mut effects) = Controller::new(configuration()?, 4);
    let root = runner.incoming_call(waiting_call()?, 0)??;
    let Ok(Effect::Start { key, .. }) = effects.try_recv() else {
        return Err(ControlError::Capacity);
    };
    for key in [key, root] {
        runner.apply_signal(
            Signal::Milestone {
                key,
                milestone: Milestone::Answered,
            },
            0,
        )?;
    }
    let mut polls = 0_u32;
    {
        let mut serving = std::pin::pin!(runner.serve());
        let _subscription = tokio::select! {
            biased;
            subscription = controller.app_events(credentials()?) => subscription?,
            served = &mut serving => return Err(failure(format!("the runner stopped: {served:?}"))),
        };
        progress(&mut serving).await?;
        let counted = std::future::poll_fn(|context| {
            polls += 1;
            serving.as_mut().poll(context)
        });
        tokio::select! {
            biased;
            () = tokio::time::sleep(Duration::from_secs(3600)) => {}
            served = counted => return Err(failure(format!("the runner stopped: {served:?}"))),
        }
    }
    assert_eq!(
        polls, 1,
        "a runner with a connected call woke without an event"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_abandoned_reload_requester_wakes_the_runner() -> Result<(), ControlError> {
    let (controller, mut runner, _effects) = Controller::new(configuration()?, 4);
    abandoned(controller.reload(configuration()?)).await;
    assert!(runner.closed.try_recv().is_ok());
    Ok(())
}

#[tokio::test]
async fn a_stopped_control_service_is_distinct_from_full_admission_queues(
) -> Result<(), ControlError> {
    let (controller, runner, _effects) = Controller::new(configuration()?, 1);
    let mut reservations = Vec::new();
    while let Ok(slot) = controller.requests.clone().try_reserve_owned() {
        reservations.push(slot);
    }
    assert!(matches!(
        controller.authorize(credentials()?, None, true).await,
        Err(ControlError::Capacity)
    ));
    drop(reservations);
    drop(runner);
    let expected = "Service stopped";
    let error = controller
        .authorize(credentials()?, None, true)
        .await
        .err()
        .ok_or(ControlError::Invalid("Expected closed service"))?;
    assert_eq!(error.to_string(), expected);
    assert_eq!(error.status(), 503);
    let error = controller
        .authorize(credentials()?, None, true)
        .await
        .err()
        .ok_or(ControlError::Invalid(
            "Expected closed authorization service",
        ))?;
    assert_eq!(error.to_string(), expected);
    Ok(())
}

#[tokio::test]
async fn a_recording_admission_needs_a_wake_at_its_deadline_and_none_after_it(
) -> Result<(), ControlError> {
    let mut runner = super::app_tests::media_office()?;
    let (id, root) = super::app_tests::originate(&mut runner)?;
    super::app_tests::answer(&mut runner, &root, 1)?;
    let peer = super::number_tests::starts(&mut runner)
        .pop()
        .ok_or(ControlError::Capacity)?
        .0;
    super::app_tests::answer(&mut runner, &peer, 2)?;
    assert_eq!(runner.wake()?, Wake::Idle);
    let (reply, mut response) = oneshot::channel();
    runner.request(
        Request::AppMedia {
            credentials: super::app_tests::desk()?,
            id,
            request: MediaRequest::Record {
                name: ChannelId::try_from("saved".to_string())?,
            },
            reply,
        },
        100,
    )?;
    assert_eq!(runner.wake()?, Wake::At(5100));
    runner.settle(5099)?;
    assert!(response.try_recv().is_err());
    assert_eq!(runner.wake()?, Wake::At(5100));
    runner.settle(5100)?;
    assert!(matches!(
        response.try_recv(),
        Ok(Err(ControlError::Capacity))
    ));
    assert_eq!(runner.wake()?, Wake::Idle);
    Ok(())
}
