use crate::{Control, ControlError, Effect};
use rusterisk_core::Wake;

fn configured(capacity: usize) -> Result<Control, ControlError> {
    let config = rusterisk_config::Config::from_toml(
        "[extensions.101]\npassword = 'first'\n[extensions.102]\npassword = 'second'",
    )
    .map_err(ControlError::Configuration)?;
    Ok(Control::with_configuration(capacity, &config))
}

#[test]
fn one_origin_timeout_releases_the_slot_once() -> Result<(), ControlError> {
    let mut control = configured(1)?;
    assert_eq!(control.expiry_wake(), Wake::Idle);
    let request = &rusterisk_api::calls::CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let (call, _) = control.call_origin(request, None, 30, 250, "now")?;
    assert!(matches!(
        control.call_origin(request, None, 30, 251, "next"),
        Err(ControlError::Capacity)
    ));
    assert_eq!(control.expiry_wake(), Wake::At(30_250));
    assert!(control.expire(30_249, "early")?.effects.is_empty());
    assert_eq!(control.expiry_wake(), Wake::At(30_250));
    let due = control.expire(30_250, "due")?;
    assert!(matches!(&due.effects[..], [Effect::Release {key}] if *key == call));
    assert_eq!(control.expiry_wake(), Wake::Idle);
    assert!(!control.has_channel(&call));
    assert!(control.expire(30_251, "again")?.effects.is_empty());
    Ok(())
}

#[test]
fn shutdown_releases_every_phone_once() -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let request = &rusterisk_api::calls::CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let (first, _) = control.call_origin(request, None, 30, 0, "now")?;
    let (second, _) = control.call_origin(request, None, 30, 0, "now")?;
    let outcome = control.shutdown("later")?;
    assert_eq!(outcome.effects.len(), 2);
    for call in [first, second] {
        assert!(!control.has_channel(&call));
        assert!(outcome
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::Release {key} if *key == call)));
    }
    assert!(control.shutdown("again")?.effects.is_empty());
    Ok(())
}

#[test]
fn a_stale_hangup_cannot_end_a_replacement_with_the_same_identifier() -> Result<(), ControlError> {
    let mut control = configured(1)?;
    let (current, _) = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: "101".into(),
            number: "102".into(),
        },
        None,
        30,
        0,
        "now",
    )?;
    let stale = crate::CallKey {
        id: current.id.clone(),
        generation: current.generation + 1,
    };
    assert!(control.hangup(&stale, "late", 1)?.effects.is_empty());
    assert!(control.has_channel(&current));
    let released = control.hangup(&current, "hangup", 2)?;
    assert!(matches!(&released.effects[..],[Effect::Release { key }] if *key == current));
    assert!(!control.has_channel(&current));
    Ok(())
}

#[test]
fn an_incoming_name_cannot_block_an_origin_or_retain_expired_settings() -> Result<(), ControlError>
{
    let mut control = configured(2)?;
    let initial = control.settings.current();
    let incoming_id = rusterisk_api::ChannelId::try_from("origin-0000000000000002".to_owned())?;
    control.incoming(
        crate::IncomingCall {
            id: incoming_id.clone(),
            endpoint: "102".into(),
            caller: "102".into(),
            extension: "101".into(),
        },
        "first",
    )?;
    let existing = control.key(&incoming_id)?;
    let placed = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: "101".into(),
            number: "102".into(),
        },
        None,
        30,
        0,
        "second",
    );
    assert_eq!(control.key(&incoming_id)?, existing);
    let ended = control.shutdown("stop")?;
    let candidate = control.settings.prepare(super::CallSettings::empty())?;
    control.settings.commit(candidate)?;
    assert!(
        control.settings.get(initial).is_err(),
        "The name collision retained the previous configuration"
    );
    let (origin, invitation) = placed?;
    assert_ne!(origin.id, incoming_id);
    assert_ne!(origin.generation, existing.generation);
    assert!(matches!(&invitation.effects[..], [Effect::Start { key, .. }] if key == &origin));
    assert_eq!(ended.effects.len(), 2);
    Ok(())
}
