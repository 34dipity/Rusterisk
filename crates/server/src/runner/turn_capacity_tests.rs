use super::{
    app_tests::{answer, desk},
    number_tests::{call, office, starts},
    CallCommand, Runner, TURN_EFFECTS,
};
use crate::{ControlError, Effect, Signal};
use rusterisk_api::calls::{CallEvent, CallId, CallRequest, CallState};

fn fill(runner: &mut Runner, key: &crate::CallKey, count: usize) -> Result<(), ControlError> {
    for _ in 0..count {
        runner.emit_effect(Effect::Ring { key: key.clone() })?;
    }
    Ok(())
}

#[test]
fn a_queued_fallback_starts_its_timeout_before_the_turn_drains() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let parent = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    fill(&mut runner, &parent, TURN_EFFECTS - 1)?;
    runner.settle(5_000)?;
    assert_eq!(runner.effect_room(), 1);
    let routing = runner.app_call(&desk()?, call.id, CallCommand::Get, 5_001)?;
    assert_eq!(routing.state, CallState::Routing);
    assert_eq!(routing.destination.as_deref(), Some("600"));
    assert_eq!(events.try_recv(), Ok(CallEvent::Updated { call: routing }));
    assert!(starts(&mut runner).is_empty());
    runner.settle(5_050)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(20_000));
    Ok(())
}

#[test]
fn a_trunk_waits_for_ordinary_room_and_keeps_the_public_number() -> Result<(), ControlError> {
    let mut runner = office()?;
    let id = CallId::try_from("outside".to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "901".into(),
    };
    let receipt = runner.app_call(
        &desk()?,
        id.clone(),
        CallCommand::Originate(request.clone()),
        0,
    )?;
    assert_eq!(receipt.state, CallState::Calling);
    let source = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing source"))?
        .0;
    fill(&mut runner, &source, TURN_EFFECTS)?;
    answer(&mut runner, &source, 50)?;
    assert_eq!(runner.pending_effects.len(), TURN_EFFECTS);
    let routing = runner.app_call(&desk()?, id.clone(), CallCommand::Get, 50)?;
    assert_eq!(routing.state, CallState::Routing);
    assert_eq!(routing.destination.as_deref(), Some("901"));
    assert_eq!(
        runner.app_call(&desk()?, id.clone(), CallCommand::Originate(request), 51)?,
        routing
    );
    answer(&mut runner, &source, 52)?;
    assert!(starts(&mut runner).is_empty());
    runner.settle(53)?;
    let attempts = starts(&mut runner);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].1, "5551200@gateway");
    let ringing = runner.app_call(&desk()?, id, CallCommand::Get, 53)?;
    assert_eq!(ringing.state, CallState::Ringing);
    assert_eq!(ringing.destination, routing.destination);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::Idle);
    runner.settle(15_050)?;
    assert!(runner.take_effect().is_none());
    assert_eq!(runner.control.call_slots().active, 2);
    Ok(())
}

#[test]
fn the_last_busy_response_cannot_start_a_forward_in_the_cleanup_reserve() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let caller = runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let phones = starts(&mut runner);
    assert_eq!(phones.len(), 2);
    fill(&mut runner, &caller, TURN_EFFECTS - 2)?;
    for (key, _) in phones {
        runner.apply_signal(Signal::Terminated { key, cause: 17 }, 4)?;
    }
    assert_eq!(runner.pending_effects.len(), TURN_EFFECTS);
    assert_eq!(runner.control.call_slots().active, 1);
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, rusterisk_core::Wake::Now);
    runner.settle(10)?;
    let attempts = starts(&mut runner);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].1, "103");
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(15_004));
    runner.settle(11)?;
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn releasing_both_phones_needs_no_invitation_room_when_all_slots_are_busy(
) -> Result<(), ControlError> {
    let config = rusterisk_config::Config::from_toml(super::number_tests::OFFICE)
        .map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 3).1.compose();
    let caller = runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let phones = starts(&mut runner);
    assert_eq!(phones.len(), 2);
    fill(&mut runner, &caller, TURN_EFFECTS - 2)?;
    runner.settle(15_000)?;
    assert_eq!(runner.control.call_slots().awaiting_release, 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(30_000));
    assert_eq!(runner.pending_effects.len(), TURN_EFFECTS);
    for _ in 0..TURN_EFFECTS - 2 {
        assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
    }
    for (phone, _) in phones {
        assert!(matches!(runner.take_effect(), Some(Effect::Release { key }) if key == phone));
    }
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn fallback_holds_the_caller_until_both_retiring_slots_are_free() -> Result<(), ControlError> {
    let config = rusterisk_config::Config::from_toml(super::number_tests::OFFICE)
        .map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 3).1.compose();
    let first = runner.incoming_call(call("101", "102")?, 0)??;
    let peer = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing ringing peer"))?
        .0;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let mut incoming = call("gateway", "5550100")?;
    incoming.id = "waiting".to_owned().try_into()?;
    let waiting = runner.incoming_call(incoming, 10)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    runner.apply_signal(
        Signal::Terminated {
            key: first.clone(),
            cause: 16,
        },
        5_009,
    )?;
    assert!(starts(&mut runner).is_empty());
    runner.settle(5_010)?;
    assert!(
        runner.control.has_channel(&waiting),
        "Fallback lost the caller during media release"
    );
    assert_eq!(runner.control.call_slots().capacity_refusals, 0);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(20_010));
    let routing = runner.app_call(&desk()?, call.id.clone(), CallCommand::Get, 5_010)?;
    assert_eq!(routing.state, CallState::Routing);
    assert_eq!(routing.destination.as_deref(), Some("600"));
    assert_eq!(
        events.try_recv(),
        Ok(CallEvent::Updated {
            call: routing.clone()
        })
    );
    drop(events);
    let mut reconnect = runner.open_app_at(&desk()?, 5_011)?;
    assert_eq!(
        reconnect.try_recv(),
        Ok(CallEvent::Snapshot {
            calls: Vec::from([routing])
        })
    );
    assert!(matches!(
        runner.app_call(
            &desk()?,
            call.id.clone(),
            CallCommand::Choose("102".into()),
            5_011
        ),
        Err(ControlError::Conflict(_))
    ));
    runner.apply_signal(Signal::MediaReleased { key: peer }, 5_012)?;
    runner.settle(5_012)?;
    assert!(runner.take_effect().is_none());
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(20_010));
    runner.apply_signal(Signal::MediaReleased { key: first }, 5_013)?;
    runner.settle(5_013)?;
    let targets = starts(&mut runner)
        .into_iter()
        .map(|(_, target)| target)
        .collect::<Vec<_>>();
    assert_eq!(targets, ["101", "102"]);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(20_010));
    let current = runner.app_call(&desk()?, call.id, CallCommand::Get, 5_013)?;
    assert_eq!(current.state, CallState::Ringing);
    assert_eq!(current.destination.as_deref(), Some("600"));
    assert_eq!(
        reconnect.try_recv(),
        Ok(CallEvent::Updated { call: current })
    );
    assert!(matches!(
        reconnect.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    Ok(())
}

#[test]
fn calling_a_group_requires_room_for_the_source_and_every_member() -> Result<(), ControlError> {
    let settings = super::number_tests::OFFICE
        .replace(
            "members = [\"101\", \"102\"]",
            "members = [\"102\", \"103\"]",
        )
        .replace("destinations = [", "destinations = [\"600\", ");
    let account = desk()?;
    let id = CallId::try_from("group".to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "600".into(),
    };
    for capacity in [2, 3] {
        let config =
            rusterisk_config::Config::from_toml(&settings).map_err(ControlError::Configuration)?;
        let mut runner = crate::Controller::new(config, capacity).1.compose();
        let prepared = runner.prepare_call(&account, id.clone(), &request);
        let placed = runner.app_call(
            &account,
            id.clone(),
            CallCommand::Originate(request.clone()),
            0,
        );
        if capacity == 2 {
            assert!(matches!(prepared, Err(ControlError::Capacity)));
            assert!(matches!(placed, Err(ControlError::Capacity)), "{placed:?}");
            assert!(starts(&mut runner).is_empty());
            assert_eq!(runner.control.call_slots().active, 0);
        } else {
            prepared?;
            assert_eq!(placed?.state, CallState::Calling);
            let mut origins = starts(&mut runner);
            assert_eq!(origins.len(), 1);
            let (origin, endpoint) = origins
                .pop()
                .ok_or(ControlError::Invalid("Missing origin"))?;
            assert_eq!(endpoint, "101");
            answer(&mut runner, &origin, 1)?;
            let group = starts(&mut runner);
            assert_eq!(group.len(), 2);
            assert_eq!(runner.control.call_slots().active, 3);
        }
    }
    Ok(())
}

#[test]
fn a_temporary_slot_shortage_keeps_the_original_choice_deadline() -> Result<(), ControlError> {
    let config = rusterisk_config::Config::from_toml(super::number_tests::OFFICE)
        .map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 3).1.compose();
    let first = runner.incoming_call(call("101", "102")?, 0)??;
    let peer = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing ringing peer"))?
        .0;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let mut incoming = call("gateway", "5550100")?;
    incoming.id = "waiting".to_owned().try_into()?;
    let waiting = runner.incoming_call(incoming, 10)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    let choose = |runner: &mut Runner, now| {
        runner.app_call(
            &desk()?,
            call.id.clone(),
            CallCommand::Choose("102".into()),
            now,
        )
    };
    let refused = choose(&mut runner, 20);
    assert!(
        matches!(refused, Err(ControlError::Capacity)),
        "{refused:?}"
    );
    assert!(runner.control.has_channel(&waiting));
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(5010));
    assert!(runner.take_effect().is_none());
    runner.apply_signal(
        Signal::Terminated {
            key: first.clone(),
            cause: 16,
        },
        21,
    )?;
    runner.apply_signal(Signal::MediaReleased { key: peer }, 22)?;
    runner.apply_signal(Signal::MediaReleased { key: first }, 23)?;
    assert!(starts(&mut runner).is_empty());
    let accepted = choose(&mut runner, 24)?;
    assert_eq!(accepted.state, CallState::Ringing);
    assert_eq!(choose(&mut runner, 25)?, accepted);
    assert_eq!(starts(&mut runner).len(), 1);
    Ok(())
}

#[test]
fn terminal_effects_do_not_reopen_an_expired_app_choice() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let first = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let mut second = call("101", "102")?;
    second.id = "second".to_owned().try_into()?;
    let other = runner.incoming_call(second, 1)??;
    assert_eq!(starts(&mut runner).len(), 1);
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    fill(&mut runner, &first, TURN_EFFECTS)?;
    runner.apply_signal(
        Signal::Terminated {
            key: other,
            cause: 16,
        },
        2,
    )?;
    let queued = runner.pending_effects.len();
    assert!(queued > TURN_EFFECTS);
    let choose = |runner: &mut Runner, now| {
        runner.app_call(
            &desk()?,
            call.id.clone(),
            CallCommand::Choose("102".into()),
            now,
        )
    };
    assert!(matches!(
        choose(&mut runner, 4_999),
        Err(ControlError::Capacity)
    ));
    assert!(matches!(
        choose(&mut runner, 5_000),
        Err(ControlError::Conflict("Destination already decided"))
    ));
    assert_eq!(runner.pending_effects.len(), queued);
    assert!(starts(&mut runner).is_empty());
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(matches!(
        choose(&mut runner, 5_001),
        Err(ControlError::Conflict(_))
    ));
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

fn full_stream_with_two_offers(
    runner: &mut Runner,
) -> Result<(tokio::sync::mpsc::Receiver<CallEvent>, CallId), ControlError> {
    let mut stream = runner.open_app(&desk()?)?;
    assert!(matches!(stream.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let mut offer = |id: &str, now| {
        let mut incoming = call("gateway", "5550100")?;
        incoming.id = id.to_owned().try_into()?;
        runner.incoming_call(incoming, now)??;
        let Ok(CallEvent::Incoming { call }) = stream.try_recv() else {
            return Err(ControlError::Invalid("Missing incoming call"));
        };
        Ok(call.id)
    };
    offer("first", 0)?;
    let second = offer("second", 1_000)?;
    for _ in 0..stream.max_capacity() {
        assert!(runner.apps.send(
            "reception",
            CallEvent::Snapshot { calls: Vec::new() },
            1_000
        ));
    }
    Ok((stream, second))
}

#[test]
fn losing_a_full_event_stream_wakes_the_other_pending_call() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, _) = full_stream_with_two_offers(&mut runner)?;
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(stream.is_closed());
    assert_eq!(runner.wake()?, rusterisk_core::Wake::Now);
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(20_000));
    runner.settle(6_000)?;
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn a_reconnect_cannot_reopen_an_offer_lost_while_building_the_snapshot() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    let mut replacement = runner.open_app_at(&desk()?, 5_000)?;
    assert!(stream.is_closed());
    let Ok(CallEvent::Snapshot { calls }) = replacement.try_recv() else {
        return Err(ControlError::Invalid("Missing call snapshot"));
    };
    assert_eq!(calls.len(), 2);
    let pending = calls
        .iter()
        .find(|call| call.id == second)
        .ok_or(ControlError::Invalid("Missing second call"))?;
    assert_eq!(pending.state, CallState::Routing);
    assert_eq!(pending.destination.as_deref(), Some("600"));
    assert_eq!(starts(&mut runner).len(), 2);
    runner.settle(5_300)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(matches!(
        replacement.try_recv(),
        Ok(CallEvent::Updated { call }) if call.id == second && call.state == CallState::Ringing
    ));
    Ok(())
}

#[test]
fn a_choice_cannot_win_after_another_offer_closes_the_stream() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    let result = runner.app_call(
        &desk()?,
        second.clone(),
        CallCommand::Choose("102".into()),
        5_000,
    );
    assert!(stream.is_closed());
    assert!(
        matches!(result, Err(ControlError::Conflict(_))),
        "{result:?}"
    );
    assert_eq!(starts(&mut runner).len(), 2);
    runner.settle(5_100)?;
    assert_eq!(starts(&mut runner).len(), 2);
    let fallback = runner.app_call(&desk()?, second, CallCommand::Get, 5_101)?;
    assert_eq!(fallback.state, CallState::Ringing);
    assert_eq!(fallback.destination.as_deref(), Some("600"));
    Ok(())
}

#[test]
fn both_groups_expire_from_the_turn_that_closed_the_stream() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, _) = full_stream_with_two_offers(&mut runner)?;
    runner.settle(5_000)?;
    assert!(stream.is_closed());
    assert_eq!(starts(&mut runner).len(), 2);
    runner.settle(5_150)?;
    assert_eq!(starts(&mut runner).len(), 2);
    runner.settle(19_999)?;
    assert!(starts(&mut runner).is_empty());
    runner.settle(20_000)?;
    let calls = starts(&mut runner);
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|(_, number)| number == "103"));
    runner.settle(20_150)?;
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn an_accepted_choice_starts_the_other_calls_timeout_on_stream_loss() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    let selected = runner.app_call(&desk()?, second, CallCommand::Choose("102".into()), 2_000)?;
    assert_eq!(selected.destination.as_deref(), Some("102"));
    assert_eq!(starts(&mut runner).len(), 1);
    assert!(stream.is_closed());
    runner.settle(2_300)?;
    assert_eq!(starts(&mut runner).len(), 2);
    runner.settle(16_999)?;
    assert!(starts(&mut runner).is_empty());
    runner.settle(17_000)?;
    let calls = starts(&mut runner);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, "103");
    Ok(())
}

#[test]
fn a_third_offer_releases_both_waiting_calls_when_the_stream_is_full() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    runner.incoming_call(call("gateway", "5550100")?, 2_000)??;
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(stream.is_closed());
    let fallback = runner.app_call(&desk()?, second, CallCommand::Get, 2_000)?;
    assert_eq!(fallback.state, CallState::Routing);
    assert_eq!(fallback.destination.as_deref(), Some("600"));
    runner.settle(2_300)?;
    assert_eq!(starts(&mut runner).len(), 4);
    runner.settle(17_000)?;
    assert_eq!(starts(&mut runner).len(), 3);
    Ok(())
}

#[test]
fn an_ended_call_can_close_the_stream_for_a_waiting_offer() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    runner.end_app_call(&desk()?, second, 2_000)?;
    assert!(stream.is_closed());
    assert!(starts(&mut runner).is_empty());
    runner.settle(2_300)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(17_000));
    Ok(())
}

#[test]
fn a_phone_hangup_keeps_the_first_lost_notification_time() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    let key = runner.control.key(&"first".to_owned().try_into()?)?;
    runner.apply_signal(Signal::Terminated { key, cause: 16 }, 2_000)?;
    assert!(stream.is_closed());
    assert!(starts(&mut runner).is_empty());
    let pending = runner.app_call(&desk()?, second, CallCommand::Get, 2_001)?;
    assert_eq!(pending.state, CallState::Routing);
    runner.settle(2_300)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(17_000));
    Ok(())
}

#[test]
fn an_outgoing_call_can_close_the_stream_for_pending_offers() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (stream, second) = full_stream_with_two_offers(&mut runner)?;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let id = CallId::try_from("outgoing".to_owned())?;
    let placed = runner.app_call(&desk()?, id, CallCommand::Originate(request), 2_000)?;
    assert_eq!(placed.state, CallState::Calling);
    assert!(stream.is_closed());
    assert_eq!(starts(&mut runner).len(), 1);
    let pending = runner.app_call(&desk()?, second, CallCommand::Get, 2_001)?;
    assert_eq!(pending.state, CallState::Routing);
    runner.settle(2_300)?;
    assert_eq!(starts(&mut runner).len(), 4);
    runner.settle(17_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    Ok(())
}

#[test]
fn a_full_stream_leaves_another_apps_choice_open() -> Result<(), ControlError> {
    let extra = r#"
[applications.support]
password = "support-pass"
destinations = ["103"]
[[routes]]
from = ["gateway"]
number = "5550102"
application = "support"
destination = "101"
"#;
    let text = format!("{}{extra}", super::number_tests::OFFICE);
    let config = rusterisk_config::Config::from_toml(&text).map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 16).1.compose();
    let (stream, _) = full_stream_with_two_offers(&mut runner)?;
    let support = super::Credentials::new("support".into(), "support-pass".into())?;
    let mut other = runner.open_app_at(&support, 2_000)?;
    assert!(matches!(other.try_recv(), Ok(CallEvent::Snapshot { calls }) if calls.is_empty()));
    runner.incoming_call(call("gateway", "5550102")?, 2_000)??;
    let Ok(CallEvent::Incoming { call }) = other.try_recv() else {
        return Err(ControlError::Invalid("Missing support call"));
    };
    runner.settle(5_000)?;
    assert!(stream.is_closed());
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(!other.is_closed());
    let state = runner.app_call(&support, call.id.clone(), CallCommand::Get, 5_000)?;
    assert_eq!(state, call);
    let chosen = runner.app_call(&support, call.id, CallCommand::Choose("103".into()), 5_100)?;
    assert_eq!(chosen.destination.as_deref(), Some("103"));
    assert_eq!(chosen.state, CallState::Ringing);
    assert_eq!(other.try_recv(), Ok(CallEvent::Updated { call: chosen }));
    assert_eq!(starts(&mut runner).len(), 3);
    Ok(())
}

#[test]
fn a_no_answer_update_can_close_the_stream_after_the_app_deadline_check() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let mut stream = runner.open_app(&desk()?)?;
    assert!(matches!(stream.try_recv(), Ok(CallEvent::Snapshot { .. })));
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    assert!(matches!(stream.try_recv(), Ok(CallEvent::Incoming { .. })));
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert!(matches!(stream.try_recv(), Ok(CallEvent::Updated { .. })));
    let mut later = call("gateway", "5550100")?;
    later.id = "later".to_owned().try_into()?;
    runner.incoming_call(later, 18_000)??;
    let Ok(CallEvent::Incoming { call }) = stream.try_recv() else {
        return Err(ControlError::Invalid("Missing later offer"));
    };
    for _ in 0..stream.max_capacity() {
        assert!(runner.apps.send(
            "reception",
            CallEvent::Snapshot { calls: Vec::new() },
            18_000
        ));
    }
    runner.settle(20_000)?;
    assert!(stream.is_closed());
    assert_eq!(starts(&mut runner).len(), 1);
    let pending = runner.app_call(&desk()?, call.id, CallCommand::Get, 20_001)?;
    assert_eq!(pending.state, CallState::Routing);
    assert_eq!(pending.destination.as_deref(), Some("600"));
    runner.settle(20_300)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(35_000));
    Ok(())
}

#[test]
fn a_slow_app_cannot_block_an_ordinary_call_or_defer_the_fallback() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut stream = runner.open_app(&desk()?)?;
    for _ in 0..stream.max_capacity() - 1 {
        assert!(runner
            .apps
            .send("reception", CallEvent::Snapshot { calls: Vec::new() }, 0));
    }
    let first = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let group = starts(&mut runner);
    assert_eq!(group.len(), 2);
    assert!(stream.is_closed());
    runner.apply_signal(
        Signal::Terminated {
            key: first,
            cause: 16,
        },
        1,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    assert!(starts(&mut runner).is_empty());
    runner.incoming_call(call("101", "102")?, 2)??;
    assert_eq!(starts(&mut runner).len(), 1);
    while let Ok(event) = stream.try_recv() {
        assert!(matches!(event, CallEvent::Snapshot { .. }));
    }
    Ok(())
}

#[test]
fn incoming_routes_never_use_the_space_reserved_for_cleanup() -> Result<(), ControlError> {
    for (source, number, count) in [
        ("101", "102", 1),
        ("101", "901", 1),
        ("gateway", "5550101", 2),
        ("gateway", "5550100", 2),
    ] {
        let mut runner = office()?;
        let first = runner.incoming_call(call("101", "102")?, 0)??;
        starts(&mut runner);
        let second = || {
            let mut incoming = call(source, number)?;
            incoming.id = "second".to_owned().try_into()?;
            Ok::<_, ControlError>(incoming)
        };
        fill(&mut runner, &first, TURN_EFFECTS - count + 1)?;
        let before = runner.control.call_slots();
        assert!(
            matches!(
                runner.incoming_call(second()?, 1)?,
                Err(ControlError::Capacity)
            ),
            "{source} to {number}"
        );
        assert_eq!(runner.control.call_slots(), before);
        assert_eq!(runner.effect_room(), count - 1);
        assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
        runner.incoming_call(second()?, 2)??;
        assert_eq!(runner.pending_effects.len(), TURN_EFFECTS);
        assert_eq!(starts(&mut runner).len(), count);
        assert!(runner.control.has_channel(&first));
    }
    Ok(())
}

#[test]
fn a_refused_group_leaves_no_parent_to_release() -> Result<(), ControlError> {
    for number in ["5550100", "5550101"] {
        let config = rusterisk_config::Config::from_toml(super::number_tests::OFFICE)
            .map_err(ControlError::Configuration)?;
        let mut runner = crate::Controller::new(config, 2).1.compose();
        assert!(matches!(
            runner.incoming_call(call("gateway", number)?, 0)?,
            Err(ControlError::Capacity)
        ));
        let slots = runner.control.call_slots();
        assert_eq!(slots.active, 0);
        assert_eq!(slots.awaiting_release, 0);
        assert_eq!(slots.capacity_refusals, 1);
        assert!(runner.take_effect().is_none());
        runner.incoming_call(call("101", "102")?, 1)??;
        assert_eq!(starts(&mut runner).len(), 1);
    }
    Ok(())
}

#[test]
fn an_app_offer_needs_only_the_incoming_slot_until_the_app_chooses() -> Result<(), ControlError> {
    let config = rusterisk_config::Config::from_toml(super::number_tests::OFFICE)
        .map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 4).1.compose();
    let first = runner.incoming_call(call("101", "102")?, 0)??;
    starts(&mut runner);
    fill(&mut runner, &first, TURN_EFFECTS)?;
    let mut stream = runner.open_app(&desk()?)?;
    assert!(matches!(stream.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let mut incoming = call("gateway", "5550100")?;
    incoming.id = "second".to_owned().try_into()?;
    runner.incoming_call(incoming, 1)??;
    let Ok(CallEvent::Incoming { call }) = stream.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    assert_eq!(runner.control.call_slots().active, 3);
    assert!(starts(&mut runner).is_empty());
    runner.app_call(&desk()?, call.id, CallCommand::Choose("102".into()), 2)?;
    assert_eq!(starts(&mut runner).len(), 1);
    assert_eq!(runner.control.call_slots().active, 4);
    Ok(())
}

#[test]
fn simultaneous_fallbacks_wait_for_room_without_losing_the_deadline() -> Result<(), ControlError> {
    let mut runner = office()?;
    let _stream = runner.open_app(&desk()?)?;
    let first = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let mut next = call("gateway", "5550100")?;
    next.id = "second".to_owned().try_into()?;
    runner.incoming_call(next, 0)??;
    fill(&mut runner, &first, TURN_EFFECTS - 2)?;
    runner.settle(5_000)?;
    assert_eq!(runner.pending_effects.len(), TURN_EFFECTS);
    assert_eq!(runner.control.call_slots().active, 4);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::Now);
    assert_eq!(starts(&mut runner).len(), 2);
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.control.call_slots().active, 6);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(20_000));
    runner.settle(5_000)?;
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn a_late_choice_cannot_spend_the_last_place_on_a_larger_fallback() -> Result<(), ControlError> {
    let mut runner = office()?;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    let first = runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    fill(&mut runner, &first, TURN_EFFECTS - 1)?;
    assert!(matches!(
        runner.app_call(&desk()?, call.id, CallCommand::Choose("102".into()), 5_000),
        Err(ControlError::Conflict("Destination already decided"))
    ));
    assert_eq!(runner.effect_room(), 1);
    assert!(starts(&mut runner).is_empty());
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    Ok(())
}

#[test]
fn a_full_turn_never_extends_the_no_answer_destination_deadline() -> Result<(), ControlError> {
    let mut runner = office()?;
    let caller = runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let phones = starts(&mut runner);
    assert_eq!(phones.len(), 2);
    fill(&mut runner, &caller, TURN_EFFECTS)?;
    runner.settle(15_000)?;
    assert_eq!(runner.control.call_slots().awaiting_release, 2);
    for _ in 0..TURN_EFFECTS {
        assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
    }
    for (phone, _) in phones {
        assert!(matches!(runner.take_effect(), Some(Effect::Release { key }) if key == phone));
    }
    assert!(runner.take_effect().is_none());
    runner.settle(30_000)?;
    assert!(matches!(runner.take_effect(), Some(Effect::Release { key }) if key == caller));
    assert!(runner.take_effect().is_none());
    assert_eq!(runner.control.call_slots().active, 0);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::Idle);
    Ok(())
}

#[test]
fn only_the_new_invitation_waits_for_space_after_no_answer() -> Result<(), ControlError> {
    let mut runner = office()?;
    let parent = runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let ringing = starts(&mut runner);
    assert_eq!(ringing.len(), 2);
    fill(&mut runner, &parent, TURN_EFFECTS - 2)?;
    runner.settle(15_000)?;
    assert_eq!(runner.effect_room(), 0);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::Now);
    assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
    runner.settle(15_003)?;
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(30_000));
    assert_eq!(runner.pending_effects.len(), TURN_EFFECTS);
    for _ in 0..TURN_EFFECTS - 3 {
        assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
    }
    for (child, _) in ringing {
        assert!(matches!(runner.take_effect(), Some(Effect::Release { key }) if key == child));
    }
    assert!(
        matches!(runner.take_effect(), Some(Effect::Start { endpoint, .. }) if endpoint == "103")
    );
    runner.settle(15_004)?;
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn a_decided_destination_stays_a_conflict_even_when_no_invitations_fit() -> Result<(), ControlError>
{
    for before in [0, 2] {
        let mut runner = office()?;
        let mut events = runner.open_app(&desk()?)?;
        assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
        let first = runner.incoming_call(call("gateway", "5550100")?, 0)??;
        let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
            return Err(ControlError::Invalid("Missing incoming call"));
        };
        fill(&mut runner, &first, TURN_EFFECTS - before)?;
        let choice = |to: &str| CallCommand::Choose(to.to_owned());
        assert!(matches!(
            runner.app_call(&desk()?, call.id.clone(), choice("102"), 5_000),
            Err(ControlError::Conflict("Destination already decided"))
        ));
        assert!(matches!(
            runner.app_call(&desk()?, call.id, choice("101"), 5_000),
            Err(ControlError::Forbidden)
        ));
        assert_eq!(starts(&mut runner).len(), before);
        runner.settle(5_000)?;
        assert_eq!(starts(&mut runner).len(), 2 - before);
    }
    Ok(())
}

#[tokio::test]
async fn a_slot_taken_during_storage_delays_a_reserved_call_without_losing_it(
) -> Result<(), ControlError> {
    use super::number_tests::OFFICE;
    let directory =
        tempfile::tempdir().map_err(|error| ControlError::Adapter(error.to_string()))?;
    let (port, worker) = crate::storage::StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    let config =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let (_controller, runner, _effects) = crate::Controller::new(config, 2);
    let mut runner = runner.with_storage(port)?.compose();
    let account = desk()?;
    let id = CallId::try_from("booked".to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let super::applications::CallPreparation::Reserve(Some(port)) =
        runner.prepare_call(&account, id.clone(), &request)?
    else {
        return Err(ControlError::Invalid("Missing call store"));
    };
    let reserve = || port.reserve_call("reception".to_owned(), id.clone());
    assert!(reserve()
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?);
    let incoming = runner.incoming_call(call("101", "102")?, 0)??;
    let peer = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing ringing peer"))?
        .0;
    let place = |runner: &mut Runner, command| runner.app_call(&account, id.clone(), command, 5);
    assert!(matches!(
        place(&mut runner, CallCommand::Originate(request.clone())),
        Err(ControlError::Capacity)
    ));
    runner.apply_signal(
        Signal::Terminated {
            key: incoming.clone(),
            cause: 16,
        },
        1,
    )?;
    runner.apply_signal(Signal::MediaReleased { key: peer }, 2)?;
    runner.apply_signal(Signal::MediaReleased { key: incoming }, 3)?;
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.control.call_slots().active, 0);
    assert_eq!(runner.control.call_slots().awaiting_release, 0);
    assert!(!reserve()
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?);
    let different = CallRequest {
        number: "103".into(),
        ..request.clone()
    };
    assert!(matches!(
        place(&mut runner, CallCommand::Replay(different)),
        Err(ControlError::Conflict(_))
    ));
    let first = place(&mut runner, CallCommand::Replay(request.clone()));
    let second = place(&mut runner, CallCommand::Replay(request));
    let invitations = starts(&mut runner);
    runner.close().await?;
    worker
        .close()
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    let accepted = first?;
    assert_eq!(accepted.state, CallState::Calling);
    assert_eq!(accepted, second?);
    assert_eq!(invitations.len(), 1);
    Ok(())
}

#[test]
fn a_full_turn_refuses_only_new_permitted_requests_before_storage() -> Result<(), ControlError> {
    let mut runner = office()?;
    let live = runner.incoming_call(call("101", "102")?, 0)??;
    let account = desk()?;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let current = CallId::try_from("current".to_owned())?;
    let next = CallId::try_from("pending".to_owned())?;
    runner.app_call(
        &account,
        current.clone(),
        CallCommand::Originate(request.clone()),
        1,
    )?;
    starts(&mut runner);
    fill(&mut runner, &live, TURN_EFFECTS)?;
    assert!(runner.prepare_call(&account, current, &request).is_ok());
    let forbidden = CallRequest {
        from: "101".into(),
        number: "900".into(),
    };
    assert!(matches!(
        runner.prepare_call(&account, next.clone(), &forbidden),
        Err(ControlError::Forbidden)
    ));
    assert!(matches!(
        runner.prepare_call(&account, next.clone(), &request),
        Err(ControlError::Capacity)
    ));
    assert!(starts(&mut runner).is_empty());
    assert!(runner.prepare_call(&account, next, &request).is_ok());
    Ok(())
}

#[test]
fn a_full_turn_refuses_origination_without_stopping_existing_calls() -> Result<(), ControlError> {
    let mut runner = office()?;
    let first = runner.incoming_call(call("101", "102")?, 0)??;
    starts(&mut runner);
    fill(&mut runner, &first, TURN_EFFECTS)?;
    let originate = |runner: &mut Runner| {
        runner.app_call(
            &desk()?,
            CallId::try_from("order".to_owned())?,
            CallCommand::Originate(CallRequest {
                from: "101".into(),
                number: "102".into(),
            }),
            1,
        )
    };
    assert!(matches!(
        originate(&mut runner),
        Err(ControlError::Capacity)
    ));
    assert!(runner.control.has_channel(&first));
    assert_eq!(runner.control.call_slots().active, 2);
    assert!(starts(&mut runner).is_empty());
    assert_eq!(originate(&mut runner)?.state, CallState::Calling);
    assert_eq!(starts(&mut runner).len(), 1);
    Ok(())
}

#[test]
fn dial_cancellation_checks_capacity_for_every_owned_child_before_changing_state(
) -> Result<(), ControlError> {
    for connected in [false, true] {
        let mut runner = office()?;
        let parent = runner.incoming_call(call("gateway", "5550100")?, 0)??;
        let children = starts(&mut runner);
        assert_eq!(children.len(), 2);
        if connected {
            answer(&mut runner, &children[0].0, 1)?;
            answer(&mut runner, &parent, 2)?;
            assert!(starts(&mut runner).is_empty());
        }
        let mut stream = runner.open_app(&desk()?)?;
        let Ok(CallEvent::Snapshot { mut calls }) = stream.try_recv() else {
            return Err(ControlError::Capacity);
        };
        let snapshot = calls.pop().ok_or(ControlError::Capacity)?;
        let id = snapshot.id.clone();
        fill(&mut runner, &parent, TURN_EFFECTS - 2)?;
        assert!(matches!(
            runner.end_app_call(&desk()?, id.clone(), 3),
            Err(ControlError::Capacity)
        ));
        assert_eq!(
            runner.app_call(&desk()?, id.clone(), CallCommand::Get, 3)?,
            snapshot
        );
        assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
        runner.end_app_call(&desk()?, id, 3)?;
        for _ in 0..TURN_EFFECTS - 3 {
            assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
        }
        let mut releases = 0;
        let mut removed = 0;
        while let Some(effect) = runner.take_effect() {
            if matches!(effect, Effect::Release { .. }) {
                releases += 1;
            } else {
                assert!(matches!(effect, Effect::DialBridge { peer: None, .. }));
                removed += 1;
            }
        }
        assert_eq!(releases, if connected { 2 } else { 3 });
        assert_eq!(removed, usize::from(connected));
        assert_eq!(runner.control.call_slots().active, 0);
    }
    Ok(())
}
