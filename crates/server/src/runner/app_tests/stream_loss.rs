use super::{call, desk, office, starts, Credentials, Runner};
use crate::runner::{number_tests::OFFICE, CallCommand};
use crate::{ControlError, Signal};
use rusterisk_api::calls::{CallEvent, CallId, CallRequest, CallState};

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
    let text = format!("{}{extra}", OFFICE);
    let config = rusterisk_config::Config::from_toml(&text).map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 16).1.compose();
    let (stream, _) = full_stream_with_two_offers(&mut runner)?;
    let support = Credentials::new("support".into(), "support-pass".into())?;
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
