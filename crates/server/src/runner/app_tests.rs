use super::{
    number_tests::{call, office, starts},
    Credentials, Runner,
};
use crate::ControlError;
use rusterisk_api::calls::{CallEvent, CallState};
use rusterisk_core::Wake;
use tokio::sync::mpsc;

pub(super) fn desk() -> Result<Credentials, ControlError> {
    Credentials::new("reception".into(), "app-pass".into())
}

impl Runner {
    pub(super) fn open_app(
        &mut self,
        credentials: &Credentials,
    ) -> Result<mpsc::Receiver<CallEvent>, ControlError> {
        self.open_app_at(credentials, 0)
    }

    pub(super) fn open_app_at(
        &mut self,
        credentials: &Credentials,
        now: u64,
    ) -> Result<mpsc::Receiver<CallEvent>, ControlError> {
        let (reply, mut receiver) = tokio::sync::oneshot::channel();
        self.request(
            super::Request::AppEvents {
                credentials: credentials.clone(),
                reply,
            },
            now,
        )?;
        receiver
            .try_recv()
            .map_err(|_| ControlError::ServiceClosed)?
    }
}

fn connect(runner: &mut Runner) -> Result<mpsc::Receiver<CallEvent>, ControlError> {
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { calls }) if calls.is_empty()));
    Ok(events)
}

#[test]
fn only_a_connected_delegated_number_waits_five_seconds() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = connect(&mut runner)?;
    let key = runner.incoming_call(call("gateway", "5550100")?, 7)??;
    assert!(starts(&mut runner).is_empty());
    let Ok(CallEvent::Incoming { call: incoming }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    assert_ne!(incoming.id.as_str(), key.id.as_str());
    assert_eq!(incoming.from, "gateway");
    assert_eq!(incoming.caller, "101");
    assert_eq!(incoming.number, "5550100");
    assert_eq!(incoming.state, CallState::AwaitingDestination);
    assert_eq!(runner.wake()?, Wake::At(5007));
    runner.settle(5006)?;
    assert!(starts(&mut runner).is_empty());
    runner.settle(5007)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, Wake::At(20007));
    assert!(
        matches!(events.try_recv(), Ok(CallEvent::Updated { call }) if call.id == incoming.id && call.state == CallState::Ringing && call.destination.as_deref() == Some("600"))
    );
    Ok(())
}

#[test]
fn offline_and_ordinary_calls_ring_immediately() -> Result<(), ControlError> {
    let mut runner = office()?;
    runner.incoming_call(call("gateway", "5550100")?, 7)??;
    assert_eq!(starts(&mut runner).len(), 2);
    let mut direct = office()?;
    let mut events = connect(&mut direct)?;
    direct.incoming_call(call("gateway", "5550101")?, 7)??;
    assert_eq!(starts(&mut direct).len(), 2);
    assert!(events.try_recv().is_err());
    Ok(())
}

#[test]
fn a_tone_completion_from_the_other_phone_does_not_free_admission() -> Result<(), ControlError> {
    use crate::{Effect, Signal};
    let mut runner = office()?;
    let (_, source) = originate(&mut runner)?;
    answer(&mut runner, &source, 1)?;
    let (peer, _) = starts(&mut runner).pop().ok_or(ControlError::Capacity)?;
    answer(&mut runner, &peer, 2)?;
    for key in [&source, &peer] {
        runner.apply_signal(
            Signal::DtmfReady {
                key: key.clone(),
                events: u16::MAX,
            },
            3,
        )?;
    }
    let timing = rusterisk_core::DtmfTiming::new(0, 100, 100, 0)?;
    let send = |runner: &mut Runner, phone: &crate::CallKey| {
        let outcome = runner.control.send_digits(phone.id.clone(), "1", timing)?;
        let [Effect::Dtmf { key, command }] = outcome.effects.as_slice() else {
            return Err(ControlError::Invalid("Missing tone"));
        };
        assert_eq!(key, phone);
        Ok(command.token)
    };
    let first = send(&mut runner, &source)?;
    let other = send(&mut runner, &peer)?;
    for _ in 1..8 {
        send(&mut runner, &source)?;
    }
    let complete = |token| Signal::DtmfFinished {
        key: source.clone(),
        token,
    };
    assert!(matches!(
        send(&mut runner, &source),
        Err(ControlError::Capacity)
    ));
    runner.apply_signal(complete(other), 4)?;
    assert!(matches!(
        send(&mut runner, &source),
        Err(ControlError::Capacity)
    ));
    runner.apply_signal(complete(first), 5)?;
    let replacement = send(&mut runner, &source)?;
    assert_ne!(replacement, first);
    runner.apply_signal(complete(first), 6)?;
    assert!(matches!(
        send(&mut runner, &source),
        Err(ControlError::Capacity)
    ));
    Ok(())
}

#[test]
fn a_full_turn_refuses_a_destination_without_spending_the_pending_choice(
) -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = connect(&mut runner)?;
    let key = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Capacity);
    };
    for _ in 0..super::TURN_EFFECTS {
        runner.emit_effect(crate::Effect::Ring { key: key.clone() })?;
    }
    let choose = |runner: &mut Runner| {
        runner.app_call(
            &desk()?,
            call.id.clone(),
            super::CallCommand::Choose("102".into()),
            1,
        )
    };
    assert!(matches!(choose(&mut runner), Err(ControlError::Capacity)));
    assert_eq!(runner.control.call_slots().active, 1);
    assert_eq!(runner.wake()?, Wake::At(5000));
    assert!(starts(&mut runner).is_empty());
    assert_eq!(choose(&mut runner)?.state, CallState::Ringing);
    assert_eq!(starts(&mut runner).len(), 1);
    Ok(())
}

#[test]
fn a_test_call_only_rings_one_extension_until_the_requester_leaves() -> Result<(), ControlError> {
    let mut runner = office()?;
    for number in ["600", "gateway", "901"] {
        assert!(matches!(
            runner.probe(number, 3, 0),
            Err(ControlError::NotFound(_))
        ));
    }
    let (key, mut progress) = runner.probe("101", 3, 0)?;
    assert_eq!(runner.wake()?, Wake::At(3000));
    assert_eq!(starts(&mut runner), [(key.clone(), "101".into())]);
    answer(&mut runner, &key, 1)?;
    assert_eq!(*progress.borrow_and_update(), super::ProbeState::Answered);
    assert_eq!(runner.wake()?, Wake::Idle);
    assert!(starts(&mut runner).is_empty());
    drop(progress);
    runner.settle(2)?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn only_an_admitted_recording_on_the_live_call_reports_one_storage_result(
) -> Result<(), ControlError> {
    use crate::{Effect, Signal};
    let mut runner = media_office()?;
    let mut events = connect(&mut runner)?;
    let (id, root) = originate(&mut runner)?;
    answer(&mut runner, &root, 1)?;
    let peer = starts(&mut runner).pop().ok_or(ControlError::Capacity)?.0;
    answer(&mut runner, &peer, 2)?;
    while let Ok(event) = events.try_recv() {
        assert!(matches!(event, CallEvent::Updated { .. }));
    }
    for stored in [true, false] {
        let name = rusterisk_api::ChannelId::try_from("meeting".to_owned())?;
        let mut started = runner
            .control
            .record_pair(&root, root.handle(), name.clone())?;
        let Some(Effect::RecordMedia { owner, token, .. }) = started.effects.pop() else {
            return Err(ControlError::Invalid("Missing recording task"));
        };
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Ok(()),
            },
            3,
        )?;
        let finish = || Signal::RecordingFinished {
            owner: owner.clone(),
            token,
            result: if stored {
                Ok(())
            } else {
                Err(ControlError::Capacity)
            },
        };
        runner.apply_signal(finish(), 4)?;
        runner.apply_signal(finish(), 5)?;
        assert_eq!(
            events.try_recv(),
            Ok(CallEvent::RecordingFinished {
                id: id.clone(),
                name,
                stored
            })
        );
        assert_eq!(events.try_recv(), Err(mpsc::error::TryRecvError::Empty));
    }
    Ok(())
}

pub(super) fn media_office() -> Result<Runner, ControlError> {
    let text = super::number_tests::OFFICE.replace(
        "[applications.reception]",
        "[applications.reception]\nmedia = true",
    );
    let config = rusterisk_config::Config::from_toml(&text).map_err(ControlError::Configuration)?;
    let (_, runner, _) = super::Controller::new(config, 16);
    Ok(runner.compose())
}

#[test]
fn only_authorized_apps_receive_digits_from_current_participants() -> Result<(), ControlError> {
    use rusterisk_api::calls::CallSide;
    for (mut runner, permitted) in [(office()?, false), (media_office()?, true)] {
        let mut events = connect(&mut runner)?;
        let (id, root) = originate(&mut runner)?;
        let digit = |key| crate::Signal::DtmfReceived {
            key,
            digit: rusterisk_core::DtmfDigit::Hash,
            duration_ms: 160,
        };
        answer(&mut runner, &root, 1)?;
        let peer = starts(&mut runner)
            .pop()
            .ok_or(ControlError::Invalid("Missing peer"))?
            .0;
        runner.apply_signal(digit(root.clone()), 2)?;
        answer(&mut runner, &peer, 3)?;
        while let Ok(event) = events.try_recv() {
            assert!(matches!(event, CallEvent::Updated { .. }));
        }
        let mut stale = root.clone();
        stale.generation += 1;
        runner.apply_signal(digit(stale), 4)?;
        for (key, side) in [(root, CallSide::Source), (peer, CallSide::Destination)] {
            runner.apply_signal(digit(key), 5)?;
            if permitted {
                assert_eq!(
                    events.try_recv(),
                    Ok(CallEvent::Digit {
                        id: id.clone(),
                        side,
                        digit: '#',
                        duration_ms: 160
                    })
                );
            }
        }
        assert!(matches!(
            events.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }
    Ok(())
}

#[test]
fn an_outbound_permission_cannot_redirect_a_caller_to_a_trunk() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = connect(&mut runner)?;
    runner.incoming_call(call("gateway", "5550100")?, 7)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    assert_eq!(
        runner.app_call(
            &desk()?,
            call.id,
            super::CallCommand::Choose("901".into()),
            8
        ),
        Err(ControlError::Forbidden)
    );
    assert_eq!(runner.wake()?, Wake::At(5007));
    runner.settle(5007)?;
    assert_eq!(starts(&mut runner).len(), 2);
    Ok(())
}

#[test]
fn an_embedded_runner_never_forgets_an_identifier_to_accept_more_calls() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let login = desk()?;
    let request = || {
        super::CallCommand::Originate(rusterisk_api::calls::CallRequest {
            from: "101".into(),
            number: "102".into(),
        })
    };
    for index in 0..1024 {
        let id = rusterisk_api::calls::CallId::try_from(format!("booking-{index}"))?;
        runner.app_call(&login, id.clone(), request(), index)?;
        runner.end_app_call(&login, id, index)?;
        let mut origin = starts(&mut runner);
        assert_eq!(origin.len(), 1);
        let (key, _) = origin
            .pop()
            .ok_or(ControlError::Invalid("Missing origin"))?;
        runner.apply_signal(crate::Signal::MediaReleased { key }, index)?;
    }
    let extra = rusterisk_api::calls::CallId::try_from("extra".to_owned())?;
    assert_eq!(
        runner.app_call(&login, extra, request(), 1024),
        Err(ControlError::Capacity)
    );
    let first = rusterisk_api::calls::CallId::try_from("booking-0".to_owned())?;
    assert_eq!(
        runner.app_call(&login, first, request(), 1024)?.state,
        CallState::Ended
    );
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn reconnecting_also_reports_calls_that_arrived_while_offline() -> Result<(), ControlError> {
    let mut runner = office()?;
    runner.incoming_call(call("gateway", "5550100")?, 7)??;
    assert_eq!(starts(&mut runner).len(), 2);
    let mut events = runner.open_app(&desk()?)?;
    let Ok(CallEvent::Snapshot { calls }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing snapshot"));
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].state, CallState::Ringing);
    assert_eq!(calls[0].destination.as_deref(), Some("600"));
    assert_eq!(runner.wake()?, Wake::At(15_007));
    Ok(())
}

fn local_pair(
    runner: &mut Runner,
) -> Result<(rusterisk_api::calls::CallId, crate::CallKey, crate::CallKey), ControlError> {
    let (id, origin) = originate(runner)?;
    answer(runner, &origin, 1)?;
    let other = starts(runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing destination"))?
        .0;
    answer(runner, &other, 2)?;
    Ok((id, origin, other))
}

#[test]
fn a_recording_on_the_original_bridge_reports_once_after_the_source_transfers(
) -> Result<(), ControlError> {
    use crate::{Effect, Signal};
    use rusterisk_api::calls::MediaRequest;
    for stored in [true, false] {
        let mut runner = media_office()?;
        let (id, origin, _) = local_pair(&mut runner)?;
        let name = rusterisk_api::ChannelId::try_from("meeting".to_owned())?;
        assert!(starts(&mut runner).is_empty());
        let (reply, mut response) = tokio::sync::oneshot::channel();
        runner.request(
            super::Request::AppMedia {
                credentials: desk()?,
                id: id.clone(),
                request: MediaRequest::Record { name: name.clone() },
                reply,
            },
            2,
        )?;
        let Some(Effect::RecordMedia { owner, token, .. }) = runner.take_effect() else {
            return Err(ControlError::Invalid("Missing recording task"));
        };
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Ok(()),
            },
            2,
        )?;
        assert!(matches!(response.try_recv(), Ok(Ok(_))));
        super::number_tests::transfer(&mut runner, &origin, "103")?;
        let target = starts(&mut runner)
            .pop()
            .ok_or(ControlError::Invalid("Missing transfer target"))?
            .0;
        answer(&mut runner, &target, 4)?;
        assert!(!runner.control.has_channel(&origin));
        let mut events = runner.open_app_at(&desk()?, 5)?;
        assert!(
            matches!(events.try_recv(), Ok(CallEvent::Snapshot { calls })
            if matches!(calls.as_slice(), [current] if current.id == id && current.destination.as_deref() == Some("103")))
        );
        for now in [6, 7] {
            runner.apply_signal(
                Signal::RecordingFinished {
                    owner: owner.clone(),
                    token,
                    result: if stored {
                        Ok(())
                    } else {
                        Err(ControlError::Capacity)
                    },
                },
                now,
            )?;
        }
        assert_eq!(
            events.try_recv(),
            Ok(CallEvent::RecordingFinished { id, name, stored })
        );
        assert_eq!(events.try_recv(), Err(mpsc::error::TryRecvError::Empty));
    }
    Ok(())
}

#[test]
fn a_failed_transfer_tracks_the_original_pair_under_the_same_id() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (id, origin, _) = local_pair(&mut runner)?;
    super::number_tests::transfer(&mut runner, &origin, "103")?;
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing transfer target"))?
        .0;
    runner.apply_signal(
        crate::Signal::Terminated {
            key: target,
            cause: 17,
        },
        4,
    )?;
    let current = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 5)?;
    assert_eq!(current.destination.as_deref(), Some("102"));
    assert_eq!(current.state, CallState::Answered);
    runner.end_app_call(&desk()?, id, 6)?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn reconnecting_recovers_the_original_call_after_a_busy_outside_transfer(
) -> Result<(), ControlError> {
    let mut runner = office()?;
    let (id, origin, _) = local_pair(&mut runner)?;
    let mut events = runner.open_app_at(&desk()?, 2)?;
    let Ok(CallEvent::Snapshot { calls }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing original call"));
    };
    let [original] = calls.as_slice() else {
        return Err(ControlError::Invalid("Expected one original call"));
    };
    assert_eq!(original.id, id);
    assert_eq!(original.destination.as_deref(), Some("102"));
    super::number_tests::transfer(&mut runner, &origin, "901")?;
    let (target, _) = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing outside destination"))?;
    let Ok(CallEvent::Updated { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing transfer update"));
    };
    assert_eq!(call.id, id);
    assert_eq!(call.number, original.number);
    assert_eq!(call.destination.as_deref(), Some("901"));
    let mut resumed = runner.open_app_at(&desk()?, 4)?;
    assert!(matches!(resumed.try_recv(), Ok(CallEvent::Snapshot { calls }) if calls == [call]));
    runner.apply_signal(
        crate::Signal::Terminated {
            key: target,
            cause: 17,
        },
        5,
    )?;
    assert_eq!(
        resumed.try_recv(),
        Ok(CallEvent::Updated {
            call: original.clone()
        })
    );
    let current = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 6)?;
    assert_eq!(&current, original);
    runner.end_app_call(&desk()?, id, 7)?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn an_outside_transfer_reports_the_dialed_number_under_the_original_call_id(
) -> Result<(), ControlError> {
    let mut runner = office()?;
    let (id, origin, _) = local_pair(&mut runner)?;
    super::number_tests::transfer(&mut runner, &origin, "901")?;
    let mut attempts = starts(&mut runner);
    assert_eq!(attempts.len(), 1);
    let (target, resource) = attempts
        .pop()
        .ok_or(ControlError::Invalid("Missing outside destination"))?;
    assert_eq!(resource, "5551200@gateway");
    let ringing = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 4)?;
    assert_eq!(ringing.number, "102");
    assert_eq!(ringing.state, CallState::Ringing);
    assert_eq!(ringing.destination.as_deref(), Some("901"));
    answer(&mut runner, &target, 5)?;
    let current = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 6)?;
    assert_eq!(current.id, id);
    assert_eq!(current.state, CallState::Answered);
    assert_eq!(current.destination, ringing.destination);
    runner.end_app_call(&desk()?, id, 7)?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn transferring_the_origin_keeps_the_call_id_live_after_the_source_leaves(
) -> Result<(), ControlError> {
    let mut runner = office()?;
    let (id, origin, other) = local_pair(&mut runner)?;
    super::number_tests::transfer(&mut runner, &origin, "103")?;
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing transfer target"))?
        .0;
    runner.apply_signal(
        crate::Signal::Terminated {
            key: origin,
            cause: 16,
        },
        4,
    )?;
    let ringing = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 4)?;
    assert_eq!(ringing.state, CallState::Ringing);
    assert_eq!(ringing.destination.as_deref(), Some("103"));
    answer(&mut runner, &target, 5)?;
    let current = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 6)?;
    assert_eq!(current.state, CallState::Answered);
    assert_eq!(current.id, id);
    runner.end_app_call(&desk()?, id, 7)?;
    assert!(!runner.control.has_channel(&other));
    assert!(!runner.control.has_channel(&target));
    Ok(())
}

#[test]
fn answering_a_call_does_not_claim_two_way_media() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = connect(&mut runner)?;
    let (id, origin) = originate(&mut runner)?;
    answer(&mut runner, &origin, 1)?;
    let other = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing destination"))?
        .0;
    answer(&mut runner, &other, 2)?;
    assert_eq!(
        runner
            .app_call(&desk()?, id.clone(), super::CallCommand::Get, 2)?
            .state,
        CallState::Answered
    );
    let legs = runner.control.diagnose_channels()?;
    assert_eq!(legs.len(), 2);
    assert!(legs[0].bridge_id.is_some());
    assert_eq!(legs[0].bridge_id, legs[1].bridge_id);
    for (key, expected) in [(origin, CallState::Answered), (other, CallState::Connected)] {
        let connected = crate::Signal::Milestone {
            key,
            milestone: crate::Milestone::MediaConnected,
        };
        runner.apply_signal(connected.clone(), 3)?;
        runner.apply_signal(connected, 3)?;
        assert_eq!(
            runner
                .app_call(&desk()?, id.clone(), super::CallCommand::Get, 3)?
                .state,
            expected
        );
    }
    let mut states = Vec::new();
    while let Ok(CallEvent::Updated { call }) = events.try_recv() {
        assert_eq!(call.id, id);
        states.push(call.state);
    }
    assert_eq!(
        states,
        [
            CallState::Calling,
            CallState::Ringing,
            CallState::Answered,
            CallState::Connected
        ]
    );
    Ok(())
}

pub(super) fn originate(
    runner: &mut Runner,
) -> Result<(rusterisk_api::calls::CallId, crate::CallKey), ControlError> {
    let id = rusterisk_api::calls::CallId::try_from("order-1".to_owned())?;
    let request = rusterisk_api::calls::CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    runner.app_call(
        &desk()?,
        id.clone(),
        super::CallCommand::Originate(request),
        0,
    )?;
    let origin = starts(runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing first phone"))?
        .0;
    Ok((id, origin))
}

pub(super) fn answer(
    runner: &mut Runner,
    key: &crate::CallKey,
    now: u64,
) -> Result<(), ControlError> {
    runner.apply_signal(
        crate::Signal::Milestone {
            key: key.clone(),
            milestone: crate::Milestone::Answered,
        },
        now,
    )
}

#[test]
fn only_the_first_pickup_dials_the_requested_number_and_renews_the_timer(
) -> Result<(), ControlError> {
    let mut runner = office()?;
    let (id, origin) = originate(&mut runner)?;
    assert_eq!(runner.wake()?, Wake::At(15_000));
    answer(&mut runner, &origin, 99)?;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 1);
    assert_eq!(invitations[0].1, "102");
    assert_eq!(runner.wake()?, Wake::At(15_099));
    let current = runner.app_call(&desk()?, id, super::CallCommand::Get, 100)?;
    assert_eq!(current.state, CallState::Ringing);
    assert_eq!(current.destination.as_deref(), Some("102"));
    answer(&mut runner, &origin, 101)?;
    assert!(starts(&mut runner).is_empty());
    answer(&mut runner, &invitations[0].0, 102)?;
    assert_eq!(runner.wake()?, Wake::Idle);
    runner.settle(16_000)?;
    assert_eq!(runner.control.call_slots().active, 2);
    Ok(())
}

#[test]
fn an_abandoned_reconnect_preserves_the_live_app_and_its_pending_call() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let mut current = connect(&mut runner)?;
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = current.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    let (reply, receiver) = tokio::sync::oneshot::channel();
    drop(receiver);
    runner.request(
        super::Request::AppEvents {
            credentials: desk()?,
            reply,
        },
        1,
    )?;
    runner.settle(1)?;
    assert!(!current.is_closed());
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, Wake::At(5_000));
    runner.app_call(
        &desk()?,
        call.id.clone(),
        super::CallCommand::Choose("103".into()),
        2,
    )?;
    let invited = starts(&mut runner);
    assert!(matches!(invited.as_slice(), [(_, number)] if number == "103"));
    assert!(
        matches!(current.try_recv(), Ok(CallEvent::Updated { call: update }) if update.id == call.id)
    );
    Ok(())
}

#[test]
fn a_reconnect_cannot_undo_a_disconnect_before_the_next_turn() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut stream = connect(&mut runner)?;
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = stream.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    drop(stream);
    let mut replacement = runner.open_app_at(&desk()?, 1)?;
    assert!(matches!(
        runner.app_call(
            &desk()?,
            call.id.clone(),
            super::CallCommand::Choose("103".into()),
            1,
        ),
        Err(ControlError::Conflict(_))
    ));
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(matches!(
        replacement.try_recv(),
        Ok(CallEvent::Snapshot { calls })
            if matches!(calls.as_slice(), [current] if current.id == call.id
                && current.state == CallState::Ringing
                && current.destination.as_deref() == Some("600"))
    ));
    runner.settle(5_000)?;
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn reconnecting_sees_only_current_calls_with_the_same_id() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut first = connect(&mut runner)?;
    let root = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call: incoming }) = first.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    let mut second = runner.open_app(&desk()?)?;
    assert!(matches!(second.try_recv(), Ok(CallEvent::Snapshot { calls }) if calls == [incoming]));
    assert!(first.is_closed());
    runner.settle(5_000)?;
    assert!(
        matches!(second.try_recv(), Ok(CallEvent::Updated { call }) if call.state == CallState::Ringing)
    );
    runner.apply_signal(
        crate::Signal::Terminated {
            key: root,
            cause: 16,
        },
        5_001,
    )?;
    let _third = connect(&mut runner)?;
    Ok(())
}

#[test]
fn disconnecting_an_app_releases_its_wait_without_delaying_another_call() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let events = connect(&mut runner)?;
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    assert!(starts(&mut runner).is_empty());
    drop(events);
    runner.settle(1)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, Wake::At(15_001));
    runner.settle(5_000)?;
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn caller_hangup_retires_the_app_wait_before_the_deadline() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = connect(&mut runner)?;
    let root = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call: pending }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    runner.apply_signal(
        crate::Signal::Terminated {
            key: root,
            cause: 16,
        },
        1,
    )?;
    assert_eq!(runner.wake()?, Wake::Idle);
    assert!(
        matches!(events.try_recv(), Ok(CallEvent::Updated { call }) if call.id == pending.id && call.state == CallState::Ended)
    );
    runner.settle(5000)?;
    assert!(starts(&mut runner).is_empty());
    assert!(events.try_recv().is_err());
    Ok(())
}
