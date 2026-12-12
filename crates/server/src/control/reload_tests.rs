use super::super::{CallSettings, Control, ControlError};
use crate::call_profiles::{BoundNativeProfiles, NativeTransportBinding};
use crate::{CallKey, Effect, Signal};
use rusterisk_api::diagnosis::{ChannelDiagnosis, EndpointDiagnosis};
use rusterisk_config::{Codec, Config, PhoneRoutes};
use rusterisk_core::{ContactPresence, SettingsCandidate, SettingsGeneration, SettingsLifetimes};

#[derive(Clone, Copy)]
enum Profile {
    Starting,
    Replacement,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Starting => "phone",
            Self::Replacement => "replacement",
        }
    }

    fn number(self) -> &'static str {
        match self {
            Self::Starting => "101",
            Self::Replacement => "102",
        }
    }

    fn port(self) -> u16 {
        match self {
            Self::Starting => 5061,
            Self::Replacement => 5062,
        }
    }
}

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn configuration(profile: Profile) -> Result<Config, ControlError> {
    let name = profile.name();
    let number = profile.number();
    let mut config = Config::from_toml(&format!(
        "sip = '127.0.0.1:5060'
        origins = ['https://{name}.example']
        [management]
        username = 'app'
        password = '{name}'
        [extensions.{number}]
        username = '{name}'
        password = '{name}'
        [extensions.200]
        username = 'shared'
        password = 'shared'"
    ))
    .map_err(failure)?;
    config.aors[0].contact = Some(format!("sip:{name}@127.0.0.1:{}", profile.port()));
    config.endpoints[0].codecs = Vec::from([match profile {
        Profile::Starting => Codec::Pcmu,
        Profile::Replacement => Codec::Pcma,
    }]);
    Ok(config)
}

fn configured(capacity: usize) -> Result<Control, ControlError> {
    let config = configuration(Profile::Starting)?;
    initialize(&config, capacity)
}

fn initialize(config: &Config, capacity: usize) -> Result<Control, ControlError> {
    let mut control = Control::with_configuration(capacity, config);
    let key = control.endpoint_key("200")?;
    control.signal(
        Signal::EndpointContact {
            key,
            presence: ContactPresence::Present,
        },
        "observed",
    )?;
    Ok(control)
}

fn prepare(control: &mut Control, profile: Profile) -> Result<SettingsCandidate, ControlError> {
    let config = configuration(profile)?;
    let settings = CallSettings::configured(&config);
    control.prepare_configuration(config, settings)
}

fn originate(
    control: &mut Control,
    profile: Profile,
) -> Result<(CallKey, SettingsGeneration), ControlError> {
    let (_, outcome) = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: profile.number().into(),
            number: "200".into(),
        },
        None,
        30,
        0,
        "created",
    )?;
    let [Effect::Start { key, settings, .. }] = outcome.effects.as_slice() else {
        return Err(ControlError::Invalid("Expected one queued native profile"));
    };
    Ok((key.clone(), *settings))
}

fn connected(control: &mut Control) -> Result<CallKey, ControlError> {
    let (root, _) = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: "200".into(),
            number: "101".into(),
        },
        Some(rusterisk_config::Destination::Local("101".into())),
        30,
        0,
        "created",
    )?;
    let answer = |key| Signal::Milestone {
        key,
        milestone: crate::Milestone::Answered,
    };
    let destination = control
        .signal(answer(root.clone()), "pickup")?
        .effects
        .into_iter()
        .find_map(|effect| {
            if let Effect::Start { key, .. } = effect {
                Some(key)
            } else {
                None
            }
        })
        .ok_or(ControlError::Capacity)?;
    control.signal(answer(destination), "answered")?;
    assert!(control.talking_bridge(&root).is_some());
    Ok(root)
}

#[derive(Debug, PartialEq)]
struct ControlState {
    generation: u64,
    settings: SettingsGeneration,
    endpoint: super::EndpointKey,
    channels: Vec<ChannelDiagnosis>,
    endpoints: Vec<EndpointDiagnosis>,
    routes: PhoneRoutes,
}

fn state(control: &Control) -> Result<ControlState, ControlError> {
    let settings = control.settings.current();
    Ok(ControlState {
        generation: control.generation,
        settings,
        endpoint: control.endpoint_key("200")?,
        channels: control.diagnose_channels()?,
        endpoints: control.diagnose_endpoints()?,
        routes: control
            .settings
            .get(settings)?
            .native_profiles
            .as_ref()
            .and_then(|profiles| profiles.phone_routes())
            .ok_or(ControlError::Capacity)?
            .clone(),
    })
}

fn native_profile(
    control: &mut Control,
    key: &CallKey,
    generation: SettingsGeneration,
) -> Result<(u16, Vec<Codec>), ControlError> {
    let config = configuration(Profile::Starting)?;
    let requested = config
        .transports
        .first()
        .cloned()
        .ok_or(ControlError::Capacity)?;
    let address = requested.bind;
    let binding = NativeTransportBinding::new(requested, address, 0, None);
    let bindings = BoundNativeProfiles::new([binding].into_iter().collect());
    let captured = control
        .take_native_profile(key, generation)?
        .into_profile()?
        .bind(&bindings)?;
    let engine = rusterisk_sip::Engine::new(config, [7; 32]);
    let prepared = engine.prepare_outbound(captured.sip, 0).map_err(failure)?;
    let rusterisk_sip::Destination::Static(target) = prepared.destination() else {
        return Err(ControlError::Invalid("Expected a static starting route"));
    };
    let port = target.port().ok_or(ControlError::Capacity)?;
    Ok((port, captured.media.codecs))
}

fn shared_observation(
    control: &mut Control,
    previous: super::EndpointKey,
) -> Result<(), ControlError> {
    assert!(control.diagnose_endpoint("200")?.available);
    let current = control.endpoint_key("200")?;
    assert_eq!(
        current.generation,
        previous
            .generation
            .checked_add(1)
            .ok_or(ControlError::Capacity)?
    );
    control.signal(
        Signal::EndpointContact {
            key: previous,
            presence: ContactPresence::Absent,
        },
        "stale",
    )?;
    assert!(control.diagnose_endpoint("200")?.available);
    Ok(())
}

fn password(config: &Config) -> Result<&str, ControlError> {
    Ok(config
        .users
        .first()
        .ok_or(ControlError::Capacity)?
        .password
        .expose())
}

#[test]
fn control_preparation_and_cancellation_preserve_every_published_resource(
) -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let (call, starting) = originate(&mut control, Profile::Starting)?;
    connected(&mut control)?;
    let before = state(&control)?;
    let candidate = prepare(&mut control, Profile::Replacement)?;
    assert_eq!(state(&control)?, before);
    assert!(matches!(
        prepare(&mut control, Profile::Replacement),
        Err(ControlError::Capacity)
    ));
    control.cancel_configuration(candidate)?;
    assert_eq!(state(&control)?, before);
    assert_eq!(
        native_profile(&mut control, &call, starting)?,
        (5061, [Codec::Pcmu].into())
    );
    Ok(())
}

#[test]
fn control_commit_moves_new_defaults_without_recreating_live_observations(
) -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let (old, starting) = originate(&mut control, Profile::Starting)?;
    let conversation = connected(&mut control)?;
    let channel = control.diagnose_channel(&old.id)?;
    let bridge = control.talking_bridge(&conversation);
    let observation = control.endpoint_key("200")?;
    let prepared = prepare(&mut control, Profile::Replacement)?;
    let replacement = control.commit_configuration(prepared)?;
    assert_eq!(control.diagnose_channel(&old.id)?, channel);
    assert_eq!(control.talking_bridge(&conversation), bridge);
    shared_observation(&mut control, observation)?;
    assert!(control.endpoint_key("101").is_err());
    assert!(control.endpoint_key("102").is_ok());
    assert_eq!(password(&replacement)?, "replacement");
    assert_eq!(replacement.origins, ["https://replacement.example"]);
    let (new, current) = originate(&mut control, Profile::Replacement)?;
    assert_ne!(current, starting);
    assert!(control.phone_routes(&old)?.ring("101").is_some());
    assert!(control.phone_routes(&old)?.ring("102").is_none());
    assert_eq!(
        Some(control.phone_routes(&new)?),
        replacement.phone_routes()
    );
    assert_eq!(
        native_profile(&mut control, &old, starting)?,
        (5061, [Codec::Pcmu].into())
    );
    assert_eq!(
        native_profile(&mut control, &new, current)?,
        (5062, [Codec::Pcma].into())
    );
    Ok(())
}

#[test]
fn control_commit_preserves_contact_changes_received_after_preparation() -> Result<(), ControlError>
{
    let mut control = configured(4)?;
    let previous = control.endpoint_key("200")?;
    let candidate = prepare(&mut control, Profile::Replacement)?;
    control.signal(
        Signal::EndpointContact {
            key: previous.clone(),
            presence: ContactPresence::Absent,
        },
        "updated after preparation",
    )?;
    assert!(!control.diagnose_endpoint("200")?.available);
    control.commit_configuration(candidate)?;
    assert!(!control.diagnose_endpoint("200")?.available);
    control.signal(
        Signal::EndpointContact {
            key: previous,
            presence: ContactPresence::Present,
        },
        "stale after publication",
    )?;
    assert!(!control.diagnose_endpoint("200")?.available);
    let current = control.endpoint_key("200")?;
    control.signal(
        Signal::EndpointContact {
            key: current,
            presence: ContactPresence::Present,
        },
        "current after publication",
    )?;
    assert!(control.diagnose_endpoint("200")?.available);
    Ok(())
}

#[test]
fn control_publication_rejects_settings_capacity_before_changing_any_resource(
) -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let mut retained = Vec::with_capacity(SettingsLifetimes::CAPACITY);
    for ordinal in 0..SettingsLifetimes::CAPACITY {
        retained.push(control.settings.retain(control.settings.current())?);
        if ordinal + 1 < SettingsLifetimes::CAPACITY {
            let candidate = prepare(&mut control, Profile::Starting)?;
            control.commit_configuration(candidate)?;
        }
    }
    let before = state(&control)?;
    assert!(matches!(
        prepare(&mut control, Profile::Replacement),
        Err(ControlError::Capacity)
    ));
    assert_eq!(state(&control)?, before);
    let mut retained = retained.into_iter();
    control
        .settings
        .release(retained.next().ok_or(ControlError::Capacity)?)?;
    let candidate = prepare(&mut control, Profile::Replacement)?;
    control.commit_configuration(candidate)?;
    for reference in retained {
        control.settings.release(reference)?;
    }
    Ok(())
}

#[test]
fn control_publication_checks_endpoint_generation_before_reserving_settings(
) -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let generation = control.endpoints.generation;
    control.endpoints.generation = u64::MAX;
    let before = state(&control)?;
    assert!(matches!(
        prepare(&mut control, Profile::Replacement),
        Err(ControlError::Capacity)
    ));
    assert_eq!(state(&control)?, before);
    control.endpoints.generation = generation;
    let candidate = prepare(&mut control, Profile::Replacement)?;
    control.commit_configuration(candidate)?;
    Ok(())
}

#[test]
fn control_publication_rejects_foreign_and_stale_candidates_without_losing_the_current_candidate(
) -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let mut foreign = configured(4)?;
    let foreign_candidate = prepare(&mut foreign, Profile::Replacement)?;
    let stale = prepare(&mut control, Profile::Replacement)?;
    let before = state(&control)?;
    assert!(control.commit_configuration(foreign_candidate).is_err());
    assert!(control.cancel_configuration(foreign_candidate).is_err());
    assert_eq!(state(&control)?, before);
    control.cancel_configuration(stale)?;
    let current = prepare(&mut control, Profile::Replacement)?;
    assert!(control.commit_configuration(stale).is_err());
    assert!(control.cancel_configuration(stale).is_err());
    assert_eq!(state(&control)?, before);
    let moved = control.commit_configuration(current)?;
    assert_eq!(password(&moved)?, "replacement");
    let published = state(&control)?;
    assert!(control.commit_configuration(current).is_err());
    assert!(control.cancel_configuration(current).is_err());
    assert_eq!(state(&control)?, published);
    foreign.cancel_configuration(foreign_candidate)?;
    Ok(())
}
