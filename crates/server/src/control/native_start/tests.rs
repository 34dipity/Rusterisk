use super::CallSettings;
use crate::{CallKey, Control, ControlError, Effect, Signal};
use rusterisk_api::ChannelId;
use rusterisk_config::Config;
use rusterisk_core::SettingsGeneration;

fn configured() -> Result<Control, ControlError> {
    let config = Config::from_toml(
        "[extensions.101]
        password = 'first'
        [extensions.102]
        password = 'second'
        [extensions.103]
        password = 'third'
        [groups.600]
        members = ['101', '102']",
    )
    .map_err(ControlError::Configuration)?;
    Ok(Control::with_configuration(4, &config))
}

fn start(control: &mut Control) -> Result<(CallKey, SettingsGeneration), ControlError> {
    let (_, outcome) = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: "101".into(),
            number: "102".into(),
        },
        Some(rusterisk_config::Destination::Local("102".into())),
        30,
        0,
        "accepted",
    )?;
    let [Effect::Start { key, settings, .. }] = outcome.effects.as_slice() else {
        return Err(ControlError::Invalid("Expected one native start key"));
    };
    Ok((key.clone(), *settings))
}

#[test]
fn a_native_profile_is_moved_once_without_changing_the_live_channel() -> Result<(), ControlError> {
    let mut control = configured()?;
    let (key, generation) = start(&mut control)?;
    assert!(control
        .take_native_profile(&key, generation)?
        .into_profile()
        .is_ok());
    assert!(control.take_native_profile(&key, generation).is_err());
    assert_eq!(control.key(&key.id)?, key);
    assert!(control.settings.get(generation).is_ok());
    Ok(())
}

#[test]
fn foreign_and_different_settings_keys_preserve_the_pending_capsule() -> Result<(), ControlError> {
    let mut control = configured()?;
    let foreign = configured()?;
    let (key, generation) = start(&mut control)?;
    assert!(control
        .take_native_profile(&key, foreign.settings.current())
        .is_err());
    let current = control.publish_call_settings(CallSettings::empty())?;
    assert_ne!(current, generation);
    assert!(control.take_native_profile(&key, current).is_err());
    assert!(control
        .take_native_profile(&key, generation)?
        .into_profile()
        .is_ok());
    assert_eq!(control.key(&key.id)?, key);
    Ok(())
}

#[test]
fn a_terminal_call_releases_its_settings_and_cannot_claim_a_reused_identifier(
) -> Result<(), ControlError> {
    let mut control = configured()?;
    let (previous, generation) = start(&mut control)?;
    let current = control.settings.get(generation)?.clone();
    let published = control.publish_call_settings(current)?;
    assert!(control.settings.get(generation).is_ok());
    control.signal(
        Signal::Terminated {
            key: previous.clone(),
            cause: 16,
        },
        "ended",
    )?;
    assert!(control.settings.get(generation).is_err());
    let (replacement, settings) = start(&mut control)?;
    assert_ne!(previous.generation, replacement.generation);
    assert_eq!(settings, published);
    let stale = CallKey {
        id: replacement.id.clone(),
        generation: previous.generation,
    };
    assert!(control.take_native_profile(&stale, settings).is_err());
    assert!(control.take_native_profile(&previous, generation).is_err());
    assert!(control
        .take_native_profile(&replacement, settings)?
        .into_profile()
        .is_ok());
    Ok(())
}

#[test]
fn independent_servers_have_distinct_settings_generations() -> Result<(), ControlError> {
    let control = configured()?;
    let other = configured()?;
    assert_ne!(control.settings.current(), other.settings.current());
    Ok(())
}

#[test]
fn dial_children_and_their_parent_release_the_starting_settings_together(
) -> Result<(), ControlError> {
    let mut control = configured()?;
    let id = ChannelId::try_from("parent".to_owned())?;
    control.incoming(
        crate::IncomingCall {
            id: id.clone(),
            endpoint: "103".into(),
            caller: "100".into(),
            context: "103".into(),
            extension: "600".into(),
            target: crate::IncomingTarget::Dialplan,
        },
        "incoming",
    )?;
    let parent = control.key(&id)?;
    let starting = control.settings.current();
    let started = control.ring_number(
        &parent,
        rusterisk_config::Destination::Local("600".into()),
        0,
        "start",
    )?;
    assert_eq!(started.effects.len(), 2);
    let current = control.settings.get(starting)?.clone();
    control.publish_call_settings(current)?;
    assert!(control.settings.get(starting).is_ok());
    control.signal(
        Signal::Terminated {
            key: parent,
            cause: 16,
        },
        "end",
    )?;
    assert!(control.channels.is_empty());
    assert!(control.settings.get(starting).is_err());
    Ok(())
}

#[test]
fn effect_storage_has_a_fixed_small_payload_budget() {
    assert!(core::mem::size_of::<Effect>() <= 256);
}
