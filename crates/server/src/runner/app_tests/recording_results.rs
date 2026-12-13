use super::super::{number_tests::transfer, Request};
use super::{answer, connect, desk, local_pair, media_office, starts, Runner};
use crate::{ControlError, Effect, MediaOwner, Signal};
use rusterisk_api::calls::{CallEvent, CallId, MediaRequest};
use rusterisk_api::ChannelId;
use rusterisk_core::MediaTaskToken;
use tokio::sync::{mpsc, oneshot};

struct Capture {
    owner: MediaOwner,
    token: MediaTaskToken,
    name: ChannelId,
}

impl Capture {
    fn start(runner: &mut Runner, id: &CallId, name: &str, now: u64) -> Result<Self, ControlError> {
        let name = ChannelId::try_from(name.to_owned())?;
        assert!(starts(runner).is_empty());
        let (reply, mut response) = oneshot::channel();
        runner.request(
            Request::AppMedia {
                credentials: desk()?,
                id: id.clone(),
                request: MediaRequest::Record { name: name.clone() },
                reply,
            },
            now,
        )?;
        let Some(Effect::RecordMedia { owner, token, .. }) = runner.take_effect() else {
            return Err(ControlError::Invalid("Missing recording task"));
        };
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Ok(()),
            },
            now,
        )?;
        assert!(matches!(response.try_recv(), Ok(Ok(_))));
        Ok(Self { owner, token, name })
    }

    fn finished(&self, stored: bool) -> Signal {
        Signal::RecordingFinished {
            owner: self.owner.clone(),
            token: self.token,
            result: if stored {
                Ok(())
            } else {
                Err(ControlError::Capacity)
            },
        }
    }

    fn reports_once(
        self,
        runner: &mut Runner,
        events: &mut mpsc::Receiver<CallEvent>,
        id: &CallId,
        stored: bool,
        now: u64,
    ) -> Result<(), ControlError> {
        runner.apply_signal(self.finished(stored), now)?;
        runner.apply_signal(self.finished(stored), now + 1)?;
        assert_eq!(
            events.try_recv(),
            Ok(CallEvent::RecordingFinished {
                id: id.clone(),
                name: self.name,
                stored,
            })
        );
        assert_eq!(events.try_recv(), Err(mpsc::error::TryRecvError::Empty));
        Ok(())
    }
}

#[test]
fn only_an_admitted_recording_on_the_live_call_reports_one_storage_result(
) -> Result<(), ControlError> {
    let mut runner = media_office()?;
    let mut events = connect(&mut runner)?;
    let (id, _, _) = local_pair(&mut runner)?;
    while let Ok(event) = events.try_recv() {
        assert!(matches!(event, CallEvent::Updated { .. }));
    }
    for (now, stored) in [(3, true), (6, false)] {
        let capture = Capture::start(&mut runner, &id, "meeting", now)?;
        capture.reports_once(&mut runner, &mut events, &id, stored, now + 1)?;
    }
    Ok(())
}

#[test]
fn a_late_refusal_cannot_erase_an_admitted_recording() -> Result<(), ControlError> {
    for stopping in [false, true] {
        let mut runner = media_office()?;
        let (id, _, _) = local_pair(&mut runner)?;
        let capture = Capture::start(&mut runner, &id, "admitted", 3)?;
        if stopping {
            runner.app_media(
                &desk()?,
                id.clone(),
                MediaRequest::StopRecording {
                    name: capture.name.clone(),
                },
                4,
            )?;
        }
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: capture.owner.clone(),
                token: capture.token,
                result: Err(ControlError::Capacity),
            },
            5,
        )?;
        let mut events = runner.open_app_at(&desk()?, 6)?;
        assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
        capture.reports_once(&mut runner, &mut events, &id, true, 7)?;
    }
    Ok(())
}

#[test]
fn a_late_result_cannot_finish_the_recording_on_the_replacement_bridge() -> Result<(), ControlError>
{
    let mut runner = media_office()?;
    let (id, origin, _) = local_pair(&mut runner)?;
    let first = Capture::start(&mut runner, &id, "original", 2)?;
    transfer(&mut runner, &origin, "103")?;
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing transfer target"))?
        .0;
    answer(&mut runner, &target, 4)?;
    let second = Capture::start(&mut runner, &id, "replacement", 5)?;
    assert_ne!(first.owner, second.owner);
    assert_ne!(first.token, second.token);
    let mut events = runner.open_app_at(&desk()?, 6)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    for (owner, token) in [
        (first.owner.clone(), second.token),
        (second.owner.clone(), first.token),
    ] {
        runner.apply_signal(
            Signal::RecordingFinished {
                owner,
                token,
                result: Ok(()),
            },
            7,
        )?;
    }
    assert_eq!(events.try_recv(), Err(mpsc::error::TryRecvError::Empty));
    first.reports_once(&mut runner, &mut events, &id, true, 8)?;
    let stop = runner.app_media(
        &desk()?,
        id.clone(),
        MediaRequest::StopRecording {
            name: second.name.clone(),
        },
        10,
    )?;
    assert!(
        matches!(stop.effects.as_slice(), [Effect::EndRecording { owner,token,.. }]
        if *owner == second.owner && *token == second.token)
    );
    second.reports_once(&mut runner, &mut events, &id, false, 11)?;
    Ok(())
}

#[test]
fn late_storage_results_never_reopen_a_closed_call() -> Result<(), ControlError> {
    let mut runner = media_office()?;
    let (id, origin, _) = local_pair(&mut runner)?;
    let capture = Capture::start(&mut runner, &id, "closed", 2)?;
    transfer(&mut runner, &origin, "103")?;
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing transfer target"))?
        .0;
    answer(&mut runner, &target, 4)?;
    runner.end_app_call(&desk()?, id, 5)?;
    assert_eq!(runner.control.call_slots().active, 0);
    let mut events = connect(&mut runner)?;
    runner.apply_signal(capture.finished(true), 6)?;
    runner.apply_signal(capture.finished(false), 7)?;
    assert!(runner
        .control
        .signal_at(capture.finished(true), "duplicate", 8)?
        .updates
        .is_empty());
    assert_eq!(events.try_recv(), Err(mpsc::error::TryRecvError::Empty));
    Ok(())
}

#[test]
fn a_busy_target_keeps_the_result_on_the_call_before_and_after_recovery() -> Result<(), ControlError>
{
    for during_transfer in [true, false] {
        let mut runner = media_office()?;
        let (id, origin, _) = local_pair(&mut runner)?;
        let capture = Capture::start(&mut runner, &id, "busy", 2)?;
        transfer(&mut runner, &origin, "103")?;
        let target = starts(&mut runner)
            .pop()
            .ok_or(ControlError::Invalid("Missing transfer target"))?
            .0;
        let busy = Signal::Terminated {
            key: target,
            cause: 17,
        };
        let pending = if during_transfer {
            Some(busy)
        } else {
            runner.apply_signal(busy, 4)?;
            None
        };
        let mut events = runner.open_app_at(&desk()?, 5)?;
        let destination = if during_transfer { "103" } else { "102" };
        assert!(
            matches!(events.try_recv(), Ok(CallEvent::Snapshot { calls })
            if matches!(calls.as_slice(), [current] if current.id == id && current.destination.as_deref() == Some(destination)))
        );
        capture.reports_once(&mut runner, &mut events, &id, true, 6)?;
        if let Some(signal) = pending {
            runner.apply_signal(signal, 8)?;
            assert!(matches!(events.try_recv(), Ok(CallEvent::Updated { call })
                if call.id == id && call.destination.as_deref() == Some("102")));
        }
        runner.end_app_call(&desk()?, id, 9)?;
        assert_eq!(runner.control.call_slots().active, 0);
    }
    Ok(())
}

#[test]
fn a_recording_on_the_original_bridge_reports_once_after_the_source_transfers(
) -> Result<(), ControlError> {
    for stored in [true, false] {
        let mut runner = media_office()?;
        let (id, origin, _) = local_pair(&mut runner)?;
        let capture = Capture::start(&mut runner, &id, "meeting", 2)?;
        transfer(&mut runner, &origin, "103")?;
        let target = starts(&mut runner)
            .pop()
            .ok_or(ControlError::Invalid("Missing transfer target"))?
            .0;
        answer(&mut runner, &target, 4)?;
        assert!(!runner.control.has_channel(&origin));
        let mut events = runner.open_app_at(&desk()?, 5)?;
        assert!(
            matches!(events.try_recv(), Ok(CallEvent::Snapshot { calls })
            if matches!(calls.as_slice(), [current] if current.id == id && current.destination.as_deref() == Some("103")))
        );
        capture.reports_once(&mut runner, &mut events, &id, stored, 6)?;
    }
    Ok(())
}
