use super::{Controller, Runner};
use crate::{control::CallSettings, ControlError};
use rusterisk_api::diagnosis::Registration;
use rusterisk_config::Config;
use rusterisk_core::{ContactPresence, SettingsLifetimes};

#[path = "endpoint_queries_tests/contact_publication.rs"]
mod contact_publication;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn configuration() -> Result<Config, ControlError> {
    Config::from_toml("[extensions.101]\npassword = 'test'\n").map_err(failure)
}

fn replace(runner: &mut Runner) -> Result<(), ControlError> {
    let replacement = configuration()?;
    let settings = CallSettings::configured(&replacement);
    let candidate = runner
        .control
        .prepare_configuration(replacement, settings)?;
    runner.control.commit_configuration(candidate)?;
    Ok(())
}

fn state(runner: &Runner) -> Result<Registration, ControlError> {
    Ok(runner.control.diagnose_endpoint("101")?.registration)
}

#[test]
fn endpoint_observations_reject_old_and_foreign_settings_before_mutation(
) -> Result<(), ControlError> {
    let (_controller, mut runner, _effects) = Controller::new(configuration()?, 4);
    let starting = runner.configuration_generation();
    replace(&mut runner)?;
    let current = runner.configuration_generation();
    let foreign = SettingsLifetimes::new(2).current();
    for generation in [starting, foreign] {
        let refused =
            runner.endpoint_observation(generation, "101".into(), ContactPresence::Present, 0)?;
        assert!(refused.is_err());
    }
    assert_eq!(state(&runner)?, Registration::Absent);
    runner.endpoint_observation(current, "101".into(), ContactPresence::Present, 0)??;
    assert_eq!(state(&runner)?, Registration::Present);
    Ok(())
}
