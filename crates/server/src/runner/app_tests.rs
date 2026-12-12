use super::{
    number_tests::{call, office, starts},
    Credentials, Runner,
};
use crate::ControlError;
use rusterisk_api::calls::{CallEvent, CallState};
use rusterisk_core::Wake;
use tokio::sync::mpsc;

fn desk() -> Result<Credentials, ControlError> {
    Credentials::new("reception".into(), "app-pass".into())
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
