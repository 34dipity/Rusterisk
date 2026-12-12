use super::{
    number_tests::{call, starts, OFFICE},
    Runner,
};
use crate::{CallKey, ControlError, Controller, Signal};
use rusterisk_core::Wake;

fn group() -> Result<(Runner, CallKey, Vec<CallKey>), ControlError> {
    group_on("5550101")
}

fn group_on(number: &str) -> Result<(Runner, CallKey, Vec<CallKey>), ControlError> {
    let config =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let mut runner = Controller::new(config, 3).1.compose();
    let caller = runner.incoming_call(call("gateway", number)?, 0)??;
    let phones = starts(&mut runner)
        .into_iter()
        .map(|(key, _)| key)
        .collect::<Vec<_>>();
    assert_eq!(phones.len(), 2);
    assert_eq!(runner.control.call_slots().active, 3);
    Ok((runner, caller, phones))
}

#[test]
fn an_unanswered_group_forwards_once_when_a_phone_releases_its_slot() -> Result<(), ControlError> {
    let (mut runner, caller, phones) = group()?;
    runner.settle(15_000)?;
    assert!(
        runner.control.has_channel(&caller),
        "The caller left before a phone could release its slot"
    );
    assert_eq!(runner.control.call_slots().awaiting_release, 2);
    assert_eq!(runner.control.call_slots().capacity_refusals, 0);
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, Wake::At(30_000));
    runner.apply_signal(
        Signal::MediaReleased {
            key: phones[1].clone(),
        },
        15_001,
    )?;
    assert_eq!(runner.wake()?, Wake::Now);
    runner.settle(15_001)?;
    let forwarded = starts(&mut runner);
    assert_eq!(forwarded.len(), 1);
    assert_eq!(forwarded[0].1, "103");
    for phone in phones {
        runner.apply_signal(Signal::MediaReleased { key: phone }, 15_002)?;
        runner.settle(15_002)?;
    }
    assert_eq!(runner.wake()?, Wake::At(30_000));
    assert!(starts(&mut runner).is_empty());
    assert!(runner.control.has_channel(&caller));
    runner.settle(30_000)?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn a_busy_group_ignores_stale_releases_and_keeps_its_starting_routes() -> Result<(), ControlError> {
    let (mut runner, caller, phones) = group()?;
    let initial = runner.configuration_generation();
    for key in &phones {
        runner.apply_signal(
            Signal::Terminated {
                key: key.clone(),
                cause: 17,
            },
            2,
        )?;
    }
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, Wake::At(15_002));

    let replacement =
        rusterisk_config::Config::from_toml(&OFFICE.replace("busy = \"103\"", "busy = \"102\""))
            .map_err(ControlError::Configuration)?;
    let settings = crate::control::CallSettings::configured(&replacement);
    let candidate = runner
        .control
        .prepare_configuration(replacement, settings)?;
    runner.config = runner.control.commit_configuration(candidate)?;
    assert_ne!(runner.configuration_generation(), initial);

    let mut wrong = phones[0].clone();
    wrong.generation += 64;
    runner.apply_signal(Signal::MediaReleased { key: wrong }, 3)?;
    runner.settle(3)?;
    assert_eq!(runner.wake()?, Wake::At(15_002));
    assert_eq!(runner.control.call_slots().awaiting_release, 2);
    assert!(starts(&mut runner).is_empty());

    runner.apply_signal(
        Signal::MediaReleased {
            key: phones[0].clone(),
        },
        4,
    )?;
    runner.settle(4)?;
    assert!(
        matches!(runner.take_effect(), Some(crate::Effect::Start { endpoint, settings, .. })
        if endpoint == "103" && settings == initial)
    );
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, Wake::At(15_002));
    assert!(runner.control.has_channel(&caller));
    Ok(())
}

#[test]
fn caller_departure_drops_the_pending_forward_before_slot_reuse() -> Result<(), ControlError> {
    let (mut runner, caller, mut phones) = group()?;
    runner.settle(15_000)?;
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, Wake::At(30_000));
    runner.apply_signal(
        Signal::Terminated {
            key: caller.clone(),
            cause: 16,
        },
        15_001,
    )?;
    assert!(matches!(runner.take_effect(), Some(crate::Effect::Release { key }) if key == caller));
    assert_eq!(runner.control.call_slots().active, 0);
    assert_eq!(runner.control.call_slots().awaiting_release, 3);
    phones.push(caller);
    for key in phones {
        runner.apply_signal(Signal::MediaReleased { key }, 15_002)?;
        runner.settle(15_002)?;
    }
    runner.settle(30_000)?;
    assert_eq!(runner.control.call_slots().awaiting_release, 0);
    assert_eq!(runner.control.call_slots().capacity_refusals, 0);
    assert_eq!(runner.wake()?, Wake::Idle);
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn trunk_admission_ends_at_the_starting_phones_timeout_after_pickup() -> Result<(), ControlError> {
    use super::app_tests::{answer, desk};
    use rusterisk_api::calls::{CallId, CallRequest, CallState};

    let one_second = OFFICE.replace("[extensions.101]", "[extensions.101]\ntimeout = 1");
    let config =
        rusterisk_config::Config::from_toml(&one_second).map_err(ControlError::Configuration)?;
    let mut runner = Controller::new(config, 3).1.compose();
    let id = CallId::try_from("outside".to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "901".into(),
    };
    runner.app_call(
        &desk()?,
        id.clone(),
        super::CallCommand::Originate(request.clone()),
        0,
    )?;
    let source = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing source"))?
        .0;
    let other = runner.incoming_call(call("102", "103")?, 1)??;
    let phone = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing phone"))?
        .0;
    runner.apply_signal(
        Signal::Terminated {
            key: other.clone(),
            cause: 16,
        },
        2,
    )?;
    assert!(starts(&mut runner).is_empty());

    let changed =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let settings = crate::control::CallSettings::configured(&changed);
    let candidate = runner.control.prepare_configuration(changed, settings)?;
    runner.config = runner.control.commit_configuration(candidate)?;
    answer(&mut runner, &source, 50)?;
    assert_eq!(runner.wake()?, Wake::At(1_050));
    runner.settle(1_049)?;
    assert!(runner.control.has_channel(&source));
    assert!(runner.take_effect().is_none());
    runner.apply_signal(Signal::MediaReleased { key: phone }, 1_050)?;
    runner.settle(1_050)?;
    assert!(matches!(runner.take_effect(), Some(crate::Effect::Release { key }) if key == source));
    assert_eq!(runner.control.call_slots().active, 0);
    let receipt = runner.app_call(&desk()?, id, super::CallCommand::Originate(request), 1_051)?;
    assert_eq!(receipt.state, CallState::Ended);
    for key in [source, other] {
        runner.apply_signal(Signal::MediaReleased { key }, 1_052)?;
    }
    assert_eq!(runner.control.call_slots().awaiting_release, 0);
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn pickup_keeps_the_accepted_call_while_an_older_phone_releases_media() -> Result<(), ControlError>
{
    use super::app_tests::{answer, desk, originate};
    use rusterisk_api::calls::{CallRequest, CallState};

    let config =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let mut runner = Controller::new(config, 3).1.compose();
    let (id, source) = originate(&mut runner)?;
    let other = runner.incoming_call(call("101", "103")?, 1)??;
    let peer = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing peer"))?
        .0;
    runner.apply_signal(
        Signal::Terminated {
            key: other.clone(),
            cause: 16,
        },
        2,
    )?;
    assert!(starts(&mut runner).is_empty());
    answer(&mut runner, &source, 3)?;
    assert!(
        runner.control.has_channel(&source),
        "Pickup lost the accepted call"
    );
    let pending = runner.app_call(&desk()?, id.clone(), super::CallCommand::Get, 3)?;
    assert_eq!(pending.state, CallState::Routing);
    assert_eq!(pending.destination.as_deref(), Some("102"));
    answer(&mut runner, &source, 4)?;
    let retry = super::CallCommand::Originate(CallRequest {
        from: "101".into(),
        number: "102".into(),
    });
    assert_eq!(runner.app_call(&desk()?, id, retry, 4)?, pending);
    assert_eq!(runner.wake()?, Wake::At(15_003));
    assert!(runner.take_effect().is_none());
    runner.apply_signal(Signal::MediaReleased { key: peer }, 5)?;
    runner.settle(5)?;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 1);
    assert_eq!(invitations[0].1, "102");
    runner.apply_signal(Signal::MediaReleased { key: other }, 6)?;
    runner.settle(6)?;
    assert!(runner.take_effect().is_none());
    assert_eq!(runner.wake()?, Wake::At(15_003));
    assert_eq!(runner.control.call_slots().capacity_refusals, 0);
    Ok(())
}

#[test]
fn expiration_uses_cleanup_space_even_when_no_invitation_fits() -> Result<(), ControlError> {
    let (mut runner, caller, _) = group()?;
    runner.settle(15_000)?;
    assert!(starts(&mut runner).is_empty());
    for _ in 0..super::TURN_EFFECTS {
        runner.emit_effect(crate::Effect::Ring {
            key: caller.clone(),
        })?;
    }
    runner.settle(30_000)?;
    assert_eq!(runner.control.call_slots().active, 0);
    assert_eq!(runner.control.call_slots().capacity_refusals, 1);
    for _ in 0..super::TURN_EFFECTS {
        assert!(matches!(
            runner.take_effect(),
            Some(crate::Effect::Ring { .. })
        ));
    }
    assert!(matches!(runner.take_effect(), Some(crate::Effect::Release { key }) if key == caller));
    assert_eq!(runner.wake()?, Wake::Idle);
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn ending_a_routed_call_cancels_the_new_number_and_releases_the_old_phones(
) -> Result<(), ControlError> {
    use super::app_tests::desk;
    use rusterisk_api::calls::{CallEvent, CallState};

    let (mut runner, caller, phones) = group_on("5550100")?;
    let mut events = runner.open_app_at(&desk()?, 1)?;
    let Ok(CallEvent::Snapshot { mut calls }) = events.try_recv() else {
        return Err(ControlError::ServiceClosed);
    };
    assert_eq!(calls.len(), 1);
    let original = calls.pop().ok_or(ControlError::NotFound("Missing group"))?;
    assert_eq!(original.state, CallState::Ringing);
    assert_eq!(original.destination.as_deref(), Some("600"));

    runner.settle(15_000)?;
    let Ok(CallEvent::Updated { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing route update"));
    };
    assert_eq!(call.id, original.id);
    assert_eq!(call.destination.as_deref(), Some("103"));
    assert_eq!(call.state, CallState::Routing);
    assert!(starts(&mut runner).is_empty());

    for now in [15_001, 15_002] {
        runner.end_app_call(&desk()?, original.id.clone(), now)?;
    }
    assert!(
        matches!(events.try_recv(), Ok(CallEvent::Updated { call }) if
        call.id == original.id && call.state == CallState::Ended)
    );
    assert!(matches!(runner.take_effect(), Some(crate::Effect::Release { key }) if key == caller));
    for key in phones.into_iter().chain([caller]) {
        runner.apply_signal(Signal::MediaReleased { key }, 15_003)?;
        runner.settle(15_003)?;
    }
    assert_eq!(runner.control.call_slots().awaiting_release, 0);
    assert_eq!(runner.wake()?, Wake::Idle);
    assert!(runner.take_effect().is_none());
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    Ok(())
}

#[test]
fn releasing_a_slot_at_the_deadline_never_places_a_late_call() -> Result<(), ControlError> {
    let (mut runner, caller, phones) = group()?;
    runner.settle(15_000)?;
    assert!(starts(&mut runner).is_empty());
    runner.apply_signal(
        Signal::MediaReleased {
            key: phones[1].clone(),
        },
        30_000,
    )?;
    runner.settle(30_000)?;
    assert!(matches!(runner.take_effect(), Some(crate::Effect::Release { key }) if key == caller));
    assert_eq!(runner.control.call_slots().active, 0);
    assert_eq!(runner.control.call_slots().capacity_refusals, 1);
    for key in [phones[0].clone(), caller] {
        runner.apply_signal(Signal::MediaReleased { key }, 30_001)?;
        runner.settle(30_001)?;
    }
    assert_eq!(runner.control.call_slots().awaiting_release, 0);
    assert_eq!(runner.control.call_slots().capacity_refusals, 1);
    assert_eq!(runner.wake()?, Wake::Idle);
    assert!(runner.take_effect().is_none());
    Ok(())
}
