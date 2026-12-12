use crate::{CallKey, Control, ControlError, Effect, Milestone, Signal};
use rusterisk_core::{AudioGate, PeerMediaDirection};

fn configured(capacity: usize) -> Result<Control, ControlError> {
    let config = rusterisk_config::Config::from_toml(
        "[extensions.101]\npassword = 'first'\n[extensions.102]\npassword = 'second'",
    )
    .map_err(ControlError::Configuration)?;
    Ok(Control::with_configuration(capacity, &config))
}

fn originate(control: &mut Control) -> Result<CallKey, ControlError> {
    let (key, _) = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: "101".into(),
            number: "102".into(),
        },
        None,
        30,
        0,
        "now",
    )?;
    Ok(key)
}

fn direction(
    control: &mut Control,
    key: &CallKey,
    direction: PeerMediaDirection,
    gate: AudioGate,
) -> Result<(), ControlError> {
    let outcome = control.signal(
        Signal::PeerDirection {
            key: key.clone(),
            direction,
        },
        "now",
    )?;
    assert!(
        matches!(&outcome.effects[..], [Effect::PeerDirection { key: actual, direction: actual_direction, gate: actual_gate, .. }] if actual == key && *actual_direction == direction && *actual_gate == gate)
    );
    Ok(())
}

#[test]
fn the_phone_reports_hold_until_its_peer_can_receive_again() -> Result<(), ControlError> {
    let mut control = configured(1)?;
    let key = originate(&mut control)?;
    control.signal(
        Signal::Milestone {
            key: key.clone(),
            milestone: Milestone::Answered,
        },
        "now",
    )?;
    for (peer, gate, held) in [
        (
            PeerMediaDirection::ReceiveOnly,
            AudioGate::IncomingMuted,
            false,
        ),
        (PeerMediaDirection::SendOnly, AudioGate::OutgoingMuted, true),
        (PeerMediaDirection::Inactive, AudioGate::Closed, true),
        (PeerMediaDirection::SendReceive, AudioGate::Open, false),
    ] {
        direction(&mut control, &key, peer, gate)?;
        assert_eq!(control.diagnose_channel(&key.id)?.held, held);
    }
    Ok(())
}

#[test]
fn initial_direction_waits_for_answer_and_duplicate_updates_have_no_effect(
) -> Result<(), ControlError> {
    let mut control = configured(1)?;
    let key = originate(&mut control)?;
    let signal = Signal::PeerDirection {
        key: key.clone(),
        direction: PeerMediaDirection::SendOnly,
    };
    assert!(control.signal(signal.clone(), "now")?.effects.is_empty());
    let answered = control.signal(
        Signal::Milestone {
            key,
            milestone: Milestone::Answered,
        },
        "now",
    )?;
    assert!(answered.effects.iter().any(|effect| matches!(
        effect,
        Effect::Gate {
            gate: AudioGate::OutgoingMuted,
            ..
        }
    )));
    assert!(control.signal(signal, "now")?.effects.is_empty());
    Ok(())
}

#[test]
fn stale_and_ended_direction_updates_do_not_control_a_replacement() -> Result<(), ControlError> {
    let mut control = configured(1)?;
    let key = originate(&mut control)?;
    control.signal(
        Signal::Terminated {
            key: key.clone(),
            cause: 16,
        },
        "now",
    )?;
    let signal = Signal::PeerDirection {
        key: key.clone(),
        direction: PeerMediaDirection::Inactive,
    };
    assert!(control.signal(signal.clone(), "now")?.effects.is_empty());
    assert_eq!(originate(&mut control), Err(ControlError::Capacity));
    control.signal(Signal::MediaReleased { key: key.clone() }, "now")?;
    let current = originate(&mut control)?;
    assert_ne!(current, key);
    assert!(control.signal(signal, "now")?.effects.is_empty());
    control.signal(
        Signal::Milestone {
            key: current.clone(),
            milestone: Milestone::Answered,
        },
        "now",
    )?;
    direction(
        &mut control,
        &current,
        PeerMediaDirection::ReceiveOnly,
        AudioGate::IncomingMuted,
    )?;
    Ok(())
}

#[test]
fn early_media_opens_only_generated_audio_until_the_phone_answers() -> Result<(), ControlError> {
    let mut control = configured(2)?;
    let id = rusterisk_api::ChannelId::try_from("incoming".to_owned())?;
    control.incoming(
        crate::IncomingCall {
            id: id.clone(),
            endpoint: "101".into(),
            caller: "caller".into(),
            extension: "102".into(),
        },
        "now",
    )?;
    let key = control.key(&id)?;
    let prepared = Signal::EarlyMediaPrepared {
        key: key.clone(),
        result: Ok(()),
    };
    let early = control.signal(prepared.clone(), "progress")?;
    assert!(
        matches!(&early.effects[..], [Effect::Gate {key: actual, gate:AudioGate::Closed, generated_audio_gate: AudioGate::Open}] if actual == &key)
    );
    assert!(control
        .signal(prepared.clone(), "repeated")?
        .effects
        .is_empty());
    let answered = control.signal(
        Signal::Milestone {
            key: key.clone(),
            milestone: Milestone::Answered,
        },
        "answer",
    )?;
    assert!(
        matches!(&answered.effects[..], [Effect::Gate {key: actual, gate:AudioGate::Open, generated_audio_gate: AudioGate::Open}] if actual == &key)
    );
    assert!(control.signal(prepared, "late")?.effects.is_empty());
    Ok(())
}

#[test]
fn a_reused_generation_does_not_grant_audio_slots_to_a_different_phone() -> Result<(), ControlError>
{
    let mut control = configured(1)?;
    let key = originate(&mut control)?;
    let wrong = CallKey {
        id: "other-phone".to_owned().try_into()?,
        generation: key.generation,
    };
    assert!(matches!(
        control.media_tasks(&crate::MediaOwner::Channel(wrong)),
        Err(ControlError::NotFound(_))
    ));
    assert!(control
        .media_tasks(&crate::MediaOwner::Channel(key))
        .is_ok());
    Ok(())
}
