use super::{answer, call, desk, local_pair, media_office, office, starts, Runner};
use crate::{ControlError, Outcome};
use rusterisk_api::calls::{CallEvent, CallId, CallSide, MediaRequest};
use rusterisk_config::Config;

pub(super) fn replace(runner: &mut Runner, media: bool) -> Result<(), ControlError> {
    let text = super::super::number_tests::OFFICE.replace(
        "[applications.reception]",
        &format!("[applications.reception]\nmedia = {media}"),
    );
    let replacement = Config::from_toml(&text).map_err(ControlError::Configuration)?;
    let settings = crate::control::CallSettings::configured(&replacement);
    let candidate = runner
        .control
        .prepare_configuration(replacement, settings)?;
    let config = runner.control.commit_configuration(candidate)?;
    runner.apps.reload(&runner.config, &config);
    runner.config = config;
    Ok(())
}

fn handoff(
    start: bool,
    phone: bool,
    current: bool,
) -> Result<(Runner, CallId, crate::CallKey), ControlError> {
    let mut runner = if start { media_office()? } else { office()? };
    let (id, initial, _) = local_pair(&mut runner)?;
    assert!(starts(&mut runner).is_empty());
    replace(&mut runner, phone)?;
    let active = runner.incoming_call(call("101", "103")?, 3)??;
    let other = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing destination"))?
        .0;
    answer(&mut runner, &other, 4)?;
    answer(&mut runner, &active, 5)?;
    let mut update = Outcome::empty();
    update.handoff(&initial, &active);
    runner.publish(&mut update, 5)?;
    replace(&mut runner, current)?;
    Ok((runner, id, active))
}

#[test]
fn sending_keys_after_handoff_requires_the_call_phone_and_current_media_settings(
) -> Result<(), ControlError> {
    for mask in 0..8 {
        let (mut runner, id, phone) = handoff(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0)?;
        runner.apply_signal(
            crate::Signal::DtmfReady {
                key: phone.clone(),
                events: u16::MAX,
            },
            6,
        )?;
        let result = runner.app_media(
            &desk()?,
            id,
            MediaRequest::SendDigits {
                side: CallSide::Source,
                digits: "1".into(),
            },
            7,
        );
        if mask == 7 {
            assert!(
                matches!(result?.effects.as_slice(), [crate::Effect::Dtmf { key, .. }] if *key == phone)
            );
        } else {
            assert!(
                matches!(result, Err(ControlError::Forbidden)),
                "settings {mask:03b}"
            );
        }
    }
    Ok(())
}

#[test]
fn receiving_keys_after_handoff_requires_all_three_media_settings() -> Result<(), ControlError> {
    for mask in 0..8 {
        let (mut runner, id, key) = handoff(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0)?;
        let mut events = runner.open_app_at(&desk()?, 6)?;
        assert!(matches!(
            events.try_recv(), Ok(CallEvent::Snapshot { calls }) if matches!(calls.as_slice(), [call] if call.id == id && call.destination.as_deref() == Some("103"))
        ));
        runner.apply_signal(
            crate::Signal::DtmfReceived {
                key,
                digit: rusterisk_core::DtmfDigit::Hash,
                duration_ms: 160,
            },
            7,
        )?;
        if mask == 7 {
            assert_eq!(
                events.try_recv(),
                Ok(CallEvent::Digit {
                    id,
                    side: CallSide::Source,
                    digit: '#',
                    duration_ms: 160,
                })
            );
        }
        assert_eq!(
            events.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty),
            "settings {mask:03b}"
        );
    }
    Ok(())
}
