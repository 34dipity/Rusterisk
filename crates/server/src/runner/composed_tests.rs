use crate::{CallKey, ControlError, Controller, Credentials, Effect, IncomingCall, Signal};
use rusterisk_api::ChannelId;
use rusterisk_config::Config;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn configuration() -> Result<Config, ControlError> {
    Config::from_toml(
        r#"
[management]
username="app"
password="test"
[extensions.101]
password="phone"
[extensions.102]
password="other"
timeout=1
"#,
    )
    .map_err(failure)
}

#[tokio::test]
async fn http_setup_holds_one_controller_until_the_listener_starts() -> Result<(), ControlError> {
    let mut config = configuration()?;
    config.http.bind.set_port(0);
    for transport in &mut config.transports {
        transport.bind.set_port(0);
    }
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, _hub, notices) = crate::media::MediaHub::new(4);
    let signaling = crate::signaling::Signaling::bind(
        config.clone(),
        controller.clone(),
        runner,
        media.clone(),
        notices,
    )
    .await?;
    let initial = controller.requests.strong_count();
    let server = crate::listener::HttpServer::bind(&config.http, controller.clone()).await?;
    let bound = controller.requests.strong_count() - initial;
    let server = server.with_media(media);
    let with_media = controller.requests.strong_count() - initial;
    let server = server.with_signaling(signaling.websocket_port());
    let ready = controller.requests.strong_count() - initial;
    drop(server);
    assert_eq!(controller.requests.strong_count(), initial);
    assert_eq!([bound, with_media, ready], [1, 1, 1]);
    Ok(())
}

fn call(name: &str) -> Result<IncomingCall, ControlError> {
    Ok(IncomingCall {
        id: ChannelId::try_from(name.to_owned())?,
        endpoint: "101".into(),
        caller: "100".into(),
        extension: "102".into(),
    })
}

// The engine reports a hangup and a new invitation in one batch.
// The composed turn applies the release only after the batch.
#[test]
fn an_invitation_after_a_hangup_in_one_batch_is_admitted_before_the_release_applies(
) -> Result<(), ControlError> {
    let (_controller, runner, _effects) = Controller::new(configuration()?, 4);
    let mut runner = runner.compose();
    let ended = runner.incoming_call(call("ended")?, 0)??;
    while runner.take_effect().is_some() {}
    runner.apply_signal(
        Signal::Terminated {
            key: ended.clone(),
            cause: 16,
        },
        1,
    )?;
    let admitted: CallKey = runner.incoming_call(call("admitted")?, 1)??;
    assert_ne!(admitted, ended);
    let mut released = false;
    while let Some(effect) = runner.take_effect() {
        released |= matches!(effect, Effect::Release { key } if key == ended);
    }
    assert!(released);
    Ok(())
}

#[test]
fn a_phone_deadline_fires_while_another_release_still_waits() -> Result<(), ControlError> {
    let (_controller, runner, _effects) = Controller::new(configuration()?, 4);
    let mut runner = runner.compose();
    let waiting = runner.incoming_call(call("waiting")?, 0)??;
    let ended = runner.incoming_call(call("ended")?, 0)??;
    while runner.take_effect().is_some() {}
    runner.apply_signal(
        Signal::Terminated {
            key: ended,
            cause: 16,
        },
        1000,
    )?;
    assert!(!runner.pending_effects.is_empty());
    runner.settle(1000)?;
    let mut released = false;
    while let Some(effect) = runner.take_effect() {
        released |= matches!(effect, Effect::Release { key } if key == waiting);
    }
    assert!(released, "The phone timeout waited for the queued effects");
    Ok(())
}

// The control loop that runs alone hands a turn's effects to its channel before the next input.
// A request behind a full channel waits for room, as it waits for a composed turn to end.
#[tokio::test]
async fn a_control_loop_alone_delivers_waiting_effects_before_the_next_request(
) -> Result<(), ControlError> {
    let (controller, mut runner, mut effects) = Controller::new(configuration()?, 4);
    let filler = CallKey {
        id: ChannelId::try_from("filler".to_owned())?,
        generation: 1,
    };
    for _ in 0..effects.max_capacity() {
        runner
            .effect_sender()?
            .try_send(Effect::Release {
                key: filler.clone(),
            })
            .map_err(failure)?;
    }
    let waiting = CallKey {
        id: ChannelId::try_from("waiting".to_owned())?,
        generation: 2,
    };
    runner.pending_effects.push_back(Effect::Release {
        key: waiting.clone(),
    });
    let requested =
        controller.authorize(Credentials::new("app".into(), "test".into())?, None, true);
    tokio::pin!(requested);
    assert!(futures_util::poll!(requested.as_mut()).is_pending());
    assert_eq!(runner.requests.len(), 1);

    let running = runner.run();
    tokio::pin!(running);
    assert!(futures_util::poll!(running.as_mut()).is_pending());
    assert!(
        futures_util::poll!(requested.as_mut()).is_pending(),
        "the request completed while the release was still waiting"
    );
    for _ in 0..effects.max_capacity() {
        let effect = effects.try_recv().map_err(failure)?;
        assert!(matches!(effect, Effect::Release { key } if key == filler));
    }
    assert!(futures_util::poll!(running.as_mut()).is_pending());
    let effect = effects.try_recv().map_err(failure)?;
    assert!(matches!(effect, Effect::Release { key } if key == waiting));
    let created = futures_util::poll!(requested.as_mut());
    assert!(
        matches!(created, std::task::Poll::Ready(Ok(_))),
        "{created:?}"
    );

    controller.shutdown();
    running.await
}

// A caller that keeps the effect receiver without reading it still sees the loop stop.
#[tokio::test(start_paused = true)]
async fn a_control_loop_alone_stops_while_its_effects_wait_for_a_reader() -> Result<(), ControlError>
{
    let (controller, mut runner, _effects) = Controller::new(configuration()?, 4);
    let filler = CallKey {
        id: ChannelId::try_from("filler".to_owned())?,
        generation: 1,
    };
    while runner
        .effect_sender()?
        .try_send(Effect::Release {
            key: filler.clone(),
        })
        .is_ok()
    {}
    runner
        .pending_effects
        .push_back(Effect::Release { key: filler });
    let running = tokio::spawn(runner.run());
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    let start = tokio::time::Instant::now();
    controller.shutdown();
    let stopped =
        rusterisk_test_support::virtual_window(std::time::Duration::from_secs(6), running)
            .await
            .map_err(|_| ControlError::Invalid("The control loop kept waiting for a reader"))?
            .map_err(failure)?;
    assert_eq!(start.elapsed(), std::time::Duration::from_secs(5));
    assert!(
        matches!(stopped, Err(ControlError::Adapter(_))),
        "{stopped:?}"
    );
    Ok(())
}
