use crate::{CallHistoryEvent, Control, ControlError, IncomingCall, IncomingTarget, Signal};
use rusterisk_api::ChannelId;

fn configured(capacity: usize) -> Result<Control, ControlError> {
    let config = rusterisk_config::Config::from_toml(
        "[extensions.101]\npassword = 'first'\n[extensions.102]\npassword = 'second'",
    )
    .map_err(ControlError::Configuration)?;
    Ok(Control::with_configuration(capacity, &config))
}

fn id(value: &str) -> Result<ChannelId, ControlError> {
    Ok(ChannelId::try_from(value.to_owned())?)
}

#[test]
fn an_incoming_call_records_its_start_and_finish_once() -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let channel = id("incoming")?;
    let admitted = control.incoming(
        IncomingCall {
            id: channel.clone(),
            endpoint: "101".into(),
            caller: "100".into(),
            context: "101".into(),
            extension: "102".into(),
            target: IncomingTarget::Dialplan,
        },
        "started",
    )?;
    let key = control.key(&channel)?;
    assert_eq!(
        admitted.history,
        [CallHistoryEvent::Started {
            key: key.clone(),
            timestamp: "started".into()
        }]
    );
    let ended = control.signal(
        Signal::Terminated {
            key: key.clone(),
            cause: 16,
        },
        "ended",
    )?;
    assert_eq!(
        ended.history,
        [CallHistoryEvent::Finished {
            key: key.clone(),
            timestamp: "ended".into()
        }]
    );
    assert!(control
        .signal(Signal::Terminated { key, cause: 16 }, "duplicate")?
        .history
        .is_empty());
    Ok(())
}

#[test]
fn outgoing_calls_have_history_before_the_phone_answers() -> Result<(), ControlError> {
    let mut control = configured(4)?;
    let (key, admitted) = control.call_origin(
        &rusterisk_api::calls::CallRequest {
            from: "101".into(),
            number: "102".into(),
        },
        Some(rusterisk_config::Destination::Local("102".into())),
        30,
        0,
        "started",
    )?;
    assert_eq!(
        admitted.history,
        [CallHistoryEvent::Started {
            key: key.clone(),
            timestamp: "started".into()
        }]
    );
    let ended = control.signal(
        Signal::Terminated {
            key: key.clone(),
            cause: 16,
        },
        "ended",
    )?;
    assert_eq!(
        ended.history,
        [CallHistoryEvent::Finished {
            key,
            timestamp: "ended".into()
        }]
    );
    assert!(control.shutdown("duplicate")?.history.is_empty());
    Ok(())
}
