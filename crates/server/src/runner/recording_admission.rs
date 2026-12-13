use super::{timestamp, Runner, MAX_PENDING_EFFECTS};
use crate::{ControlError, MediaOwner, Outcome, Signal};
use tokio::sync::oneshot;

pub(super) struct Pending {
    owner: MediaOwner,
    reply: oneshot::Sender<Result<Outcome, ControlError>>,
    outcome: Outcome,
    deadline: u64,
}

impl Pending {
    pub(super) fn new(
        owner: MediaOwner,
        reply: oneshot::Sender<Result<Outcome, ControlError>>,
        outcome: Outcome,
        deadline: u64,
    ) -> Self {
        Self {
            owner,
            reply,
            outcome,
            deadline,
        }
    }

    pub(super) fn deadline(&self) -> u64 {
        self.deadline
    }
}

impl Runner {
    pub(crate) fn apply_signal(&mut self, signal: Signal, now: u64) -> Result<(), ControlError> {
        if self.reject_new_transfer(&signal)? {
            return Ok(());
        }
        if let Signal::RecordingAdmitted { token, .. } = &signal {
            if self
                .recording_admissions
                .get(token)
                .is_some_and(|pending| pending.reply.is_closed() || now >= pending.deadline)
            {
                self.reject_recording_admission(*token, ControlError::Capacity)?;
            }
        }
        if let Signal::DtmfReceived {
            key,
            digit,
            duration_ms,
        } = &signal
        {
            self.received_digit(key, *digit, *duration_ms);
        }
        let completion = match &signal {
            Signal::RecordingAdmitted {
                owner,
                token,
                result,
            } => Some((owner.clone(), *token, result.clone())),
            Signal::RecordingFinished {
                owner,
                token,
                result,
            } => Some((
                owner.clone(),
                *token,
                Err(result
                    .as_ref()
                    .err()
                    .cloned()
                    .unwrap_or(ControlError::Adapter(
                        "Recording ended before admission".into(),
                    ))),
            )),
            Signal::AttendedTransferRequested { .. }
            | Signal::BlindTransferRequested { .. }
            | Signal::EarlyMediaPrepared { .. }
            | Signal::MediaPlaybackFinished { .. }
            | Signal::DtmfReady { .. }
            | Signal::PeerDirection { .. }
            | Signal::EndpointContact { .. }
            | Signal::DtmfFinished { .. }
            | Signal::DtmfReceived { .. }
            | Signal::Milestone { .. }
            | Signal::MediaReleased { .. }
            | Signal::Terminated { .. } => None,
        };
        self.probe_signal(&signal);
        let room = self.effect_room();
        let mut outcome = self
            .control
            .signal_in_turn(signal, &timestamp(), now, room)?;
        self.publish(&mut outcome)?;
        if let Some((owner, token, result)) = completion {
            if self
                .recording_admissions
                .get(&token)
                .is_some_and(|pending| pending.owner == owner)
            {
                let pending = self
                    .recording_admissions
                    .remove(&token)
                    .ok_or(ControlError::Capacity)?;
                let reply = result.map(|()| pending.outcome);
                if pending.reply.send(reply).is_err() {
                    let mut outcome = self.control.cancel_recording_admission(&owner, token)?;
                    self.publish(&mut outcome)?;
                }
            }
        }
        self.expire_recording_admissions(now)?;
        self.queue_disconnected_offers(now);
        Ok(())
    }

    pub(super) fn reject_detached_recordings(
        &mut self,
        generation: u64,
    ) -> Result<(), ControlError> {
        let detached = self.recording_admissions.iter().filter_map(|(token, pending)| {
            matches!(pending.owner, MediaOwner::Bridge { generation: bridge, .. } if bridge == generation).then_some(*token)
        }).collect::<Vec<_>>();
        for token in detached {
            self.reject_recording_admission(
                token,
                ControlError::Conflict("Call ended before recording started"),
            )?;
        }
        Ok(())
    }

    fn reject_recording_admission(
        &mut self,
        token: rusterisk_core::MediaTaskToken,
        reason: ControlError,
    ) -> Result<(), ControlError> {
        let pending = self
            .recording_admissions
            .remove(&token)
            .ok_or(ControlError::Capacity)?;
        let outcome = self
            .control
            .cancel_recording_admission(&pending.owner, token)?;
        for effect in outcome.effects {
            self.emit_effect(effect)?;
        }
        if pending.reply.send(Err(reason)).is_err() {
            tracing::debug!(?token, "recording requester disconnected before admission");
        }
        Ok(())
    }

    pub(super) fn expire_recording_admissions(&mut self, now: u64) -> Result<(), ControlError> {
        let expired = self
            .recording_admissions
            .iter()
            .filter_map(|(token, pending)| {
                (pending.reply.is_closed() || now >= pending.deadline).then_some(*token)
            })
            .collect::<Vec<_>>();
        for token in expired {
            let pending_budget =
                MAX_PENDING_EFFECTS.saturating_sub(self.control.terminal_effect_reserve());
            let direct = self.effect_room() > 0;
            if !direct && self.pending_effects.len() >= pending_budget {
                break;
            }
            self.reject_recording_admission(token, ControlError::Capacity)?;
        }
        Ok(())
    }

    pub(super) fn close_recording_admissions(&mut self) {
        for (token, pending) in std::mem::take(&mut self.recording_admissions) {
            if pending
                .reply
                .send(Err(ControlError::Adapter("Control task stopped".into())))
                .is_err()
            {
                tracing::debug!(?token, "recording requester disconnected during shutdown");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        app_tests::answer, clock_tests::configuration, number_tests::starts, CallCommand, Request,
        MAX_PENDING_EFFECTS,
    };
    use super::Runner;
    use crate::{CallKey, ControlError, Controller, Credentials, Effect, Outcome, Signal};
    use rusterisk_api::calls::{CallId, CallRequest, MediaRequest};
    use tokio::sync::oneshot;

    fn credentials() -> Result<Credentials, ControlError> {
        Credentials::new("app".into(), "test".into())
    }

    fn pair(runner: &mut Runner, index: usize) -> Result<(CallId, CallKey), ControlError> {
        let id = CallId::try_from(format!("pair-{index}"))?;
        runner.app_call(
            &credentials()?,
            id.clone(),
            CallCommand::Originate(CallRequest {
                from: "101".into(),
                number: "102".into(),
            }),
            0,
        )?;
        let root = starts(runner).pop().ok_or(ControlError::Capacity)?.0;
        answer(runner, &root, 1)?;
        let peer = starts(runner).pop().ok_or(ControlError::Capacity)?.0;
        answer(runner, &peer, 2)?;
        while runner.take_effect().is_some() {}
        Ok((id, root))
    }

    fn runner() -> Result<Runner, ControlError> {
        let (_, runner, _) = Controller::new(configuration()?, 64);
        Ok(runner.compose())
    }

    fn record(
        runner: &mut Runner,
        id: &CallId,
        now: u64,
    ) -> Result<oneshot::Receiver<Result<Outcome, ControlError>>, ControlError> {
        let (reply, response) = oneshot::channel();
        runner.request(
            Request::AppMedia {
                credentials: credentials()?,
                id: id.clone(),
                request: MediaRequest::Record {
                    name: id.as_str().to_owned().try_into()?,
                },
                reply,
            },
            now,
        )?;
        Ok(response)
    }

    #[test]
    fn all_phone_pairs_keep_release_capacity_when_recording_admissions_expire_together(
    ) -> Result<(), ControlError> {
        let mut runner = runner()?;
        let mut replies = Vec::new();
        let mut recordings = Vec::new();
        for index in 0..32 {
            let (id, _) = pair(&mut runner, index)?;
            replies.push(record(&mut runner, &id, 1000)?);
            let Some(Effect::RecordMedia { owner, token, .. }) = runner.take_effect() else {
                return Err(ControlError::Capacity);
            };
            recordings.push((owner, token));
        }
        assert_eq!(runner.control.call_slots().active, 64);
        let key = runner
            .control
            .diagnose_channels()?
            .pop()
            .ok_or(ControlError::Capacity)?
            .id;
        let key = runner.control.key(&key)?;
        let limit = MAX_PENDING_EFFECTS - runner.control.terminal_effect_reserve();
        for _ in 0..limit - 1 {
            runner.emit_effect(Effect::Ring { key: key.clone() })?;
        }
        runner.expire_recording_admissions(6000)?;
        assert_eq!(runner.pending_effects.len(), limit);
        assert_eq!(runner.recording_admissions.len(), 31);
        let mut ended = runner.control.shutdown("stop")?;
        runner.publish(&mut ended)?;
        assert!(runner.pending_effects.len() <= MAX_PENDING_EFFECTS);
        assert_eq!(runner.control.call_slots().active, 0);
        let mut releases = 0;
        let mut bridges = 0;
        let mut cancellations = 0;
        for _ in 0..2 {
            while let Some(effect) = runner.take_effect() {
                if matches!(effect, Effect::Release { .. }) {
                    releases += 1;
                } else if matches!(effect, Effect::DialBridge { peer: None, .. }) {
                    bridges += 1;
                } else if matches!(
                    effect,
                    Effect::EndRecording {
                        mode: crate::media::RecordingEnd::Cancel,
                        ..
                    }
                ) {
                    cancellations += 1;
                } else {
                    assert!(matches!(effect, Effect::Ring { .. }));
                }
            }
            runner.expire_recording_admissions(6000)?;
        }
        assert_eq!((releases, bridges, cancellations), (64, 32, 32));
        let mut expired = 0;
        let mut detached = 0;
        for mut reply in replies {
            match reply.try_recv() {
                Ok(Err(ControlError::Capacity)) => expired += 1,
                Ok(Err(ControlError::Conflict(_))) => detached += 1,
                _ => {
                    return Err(ControlError::Invalid(
                        "Missing rejection of a pending recording",
                    ))
                }
            }
        }
        assert_eq!((expired, detached), (1, 31));
        for (owner, token) in recordings {
            runner.apply_signal(
                Signal::RecordingFinished {
                    owner,
                    token,
                    result: Ok(()),
                },
                6001,
            )?;
        }
        Ok(())
    }

    #[test]
    fn admission_expires_at_five_seconds_and_late_success_cannot_restart_cancelled_audio(
    ) -> Result<(), ControlError> {
        let mut runner = runner()?;
        let (id, _) = pair(&mut runner, 0)?;
        let mut reply = record(&mut runner, &id, 1000)?;
        let Some(Effect::RecordMedia { owner, token, .. }) = runner.take_effect() else {
            return Err(ControlError::Capacity);
        };
        runner.expire_recording_admissions(5999)?;
        assert!(matches!(
            reply.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        runner.expire_recording_admissions(6000)?;
        assert!(matches!(reply.try_recv(), Ok(Err(ControlError::Capacity))));
        assert!(
            matches!(runner.take_effect(), Some(Effect::EndRecording{token:current,mode:crate::media::RecordingEnd::Cancel,..}) if current==token)
        );
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Ok(()),
            },
            6000,
        )?;
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Err(ControlError::Capacity),
            },
            6000,
        )?;
        assert!(runner.take_effect().is_none());
        assert!(matches!(
            record(&mut runner, &id, 6000)?.try_recv(),
            Ok(Err(ControlError::Conflict(_)))
        ));
        let mut result = runner.control.signal_at(
            Signal::RecordingFinished {
                owner,
                token,
                result: Ok(()),
            },
            "cancelled",
            6001,
        )?;
        assert!(result.updates.is_empty());
        runner.publish(&mut result)?;
        let _next = record(&mut runner, &id, 6002)?;
        assert!(
            matches!(runner.take_effect(),Some(Effect::RecordMedia{token:next,..}) if next!=token)
        );
        Ok(())
    }

    #[test]
    fn hanging_up_before_storage_replies_cancels_audio_before_releasing_the_pair(
    ) -> Result<(), ControlError> {
        let mut runner = runner()?;
        let (id, root) = pair(&mut runner, 0)?;
        let mut reply = record(&mut runner, &id, 1000)?;
        let Some(Effect::RecordMedia { owner, token, .. }) = runner.take_effect() else {
            return Err(ControlError::Capacity);
        };
        runner.apply_signal(
            Signal::Terminated {
                key: root,
                cause: 16,
            },
            1001,
        )?;
        assert!(matches!(
            reply.try_recv(),
            Ok(Err(ControlError::Conflict(_)))
        ));
        assert!(runner.recording_admissions.is_empty());
        let mut cancelled = false;
        while let Some(effect) = runner.take_effect() {
            if let Effect::EndRecording {
                token: actual,
                mode,
                ..
            } = effect
            {
                assert!(!cancelled);
                assert_eq!(token, actual);
                assert!(matches!(mode, crate::media::RecordingEnd::Cancel));
                cancelled = true;
            } else if matches!(effect, Effect::DialBridge { peer: None, .. }) {
                assert!(cancelled);
            }
        }
        assert!(cancelled);
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Ok(()),
            },
            1002,
        )?;
        let mut result = runner.control.signal_at(
            Signal::RecordingFinished {
                owner,
                token,
                result: Ok(()),
            },
            "cancelled",
            1003,
        )?;
        assert!(result.updates.is_empty());
        runner.publish(&mut result)?;
        assert!(runner.take_effect().is_none());
        Ok(())
    }

    #[test]
    fn stopping_before_admission_cannot_override_hangup_cancellation() -> Result<(), ControlError> {
        let mut runner = runner()?;
        let (id, root) = pair(&mut runner, 0)?;
        let _reply = record(&mut runner, &id, 1000)?;
        let Some(Effect::RecordMedia { name, .. }) = runner.take_effect() else {
            return Err(ControlError::Capacity);
        };
        let stop = runner.app_media(
            &credentials()?,
            id,
            MediaRequest::StopRecording { name },
            1001,
        );
        assert!(matches!(stop, Err(ControlError::Conflict(_))));
        runner.apply_signal(
            Signal::Terminated {
                key: root,
                cause: 16,
            },
            1002,
        )?;
        assert!(matches!(
            runner.take_effect(),
            Some(Effect::EndRecording {
                mode: crate::media::RecordingEnd::Cancel,
                ..
            })
        ));
        Ok(())
    }

    #[test]
    fn app_hangup_needs_room_to_cancel_the_pending_recording() -> Result<(), ControlError> {
        let mut runner = runner()?;
        let (id, root) = pair(&mut runner, 0)?;
        let mut reply = record(&mut runner, &id, 1000)?;
        assert!(matches!(
            runner.take_effect(),
            Some(Effect::RecordMedia { .. })
        ));
        while runner.effect_room() > 3 {
            runner.emit_effect(Effect::Ring { key: root.clone() })?;
        }
        assert!(matches!(
            runner.end_app_call(&credentials()?, id.clone(), 1001),
            Err(ControlError::Capacity)
        ));
        assert_eq!(runner.control.call_slots().active, 2);
        assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
        runner.end_app_call(&credentials()?, id, 1002)?;
        assert_eq!(runner.control.call_slots().active, 0);
        assert_eq!(runner.pending_effects.len(), super::super::TURN_EFFECTS);
        assert!(matches!(
            reply.try_recv(),
            Ok(Err(ControlError::Conflict(_)))
        ));
        Ok(())
    }

    #[test]
    fn a_late_cancel_cannot_discard_an_admitted_recording_after_hangup() -> Result<(), ControlError>
    {
        let mut runner = runner()?;
        let (id, root) = pair(&mut runner, 0)?;
        let mut reply = record(&mut runner, &id, 1000)?;
        let Some(Effect::RecordMedia { owner, token, .. }) = runner.take_effect() else {
            return Err(ControlError::Capacity);
        };
        runner.apply_signal(
            Signal::RecordingAdmitted {
                owner: owner.clone(),
                token,
                result: Ok(()),
            },
            1001,
        )?;
        assert!(matches!(reply.try_recv(), Ok(Ok(_))));
        runner.apply_signal(
            Signal::Terminated {
                key: root,
                cause: 16,
            },
            1002,
        )?;
        let cancelled = runner.control.cancel_recording_admission(&owner, token)?;
        assert!(cancelled.effects.is_empty());
        let finished = || Signal::RecordingFinished {
            owner: owner.clone(),
            token,
            result: Ok(()),
        };
        let mut first = runner.control.signal_at(finished(), "stored", 1003)?;
        assert_eq!(first.updates.len(), 1);
        runner.publish(&mut first)?;
        assert!(first.updates.is_empty());
        let duplicate = runner.control.signal_at(finished(), "duplicate", 1004)?;
        assert!(duplicate.updates.is_empty());
        Ok(())
    }

    #[test]
    fn admission_clock_overflow_fails_before_reserving_a_recording() -> Result<(), ControlError> {
        let mut runner = runner()?;
        let (id, _) = pair(&mut runner, 0)?;
        let mut reply = record(&mut runner, &id, u64::MAX - 4999)?;
        assert!(matches!(reply.try_recv(), Ok(Err(ControlError::Capacity))));
        assert!(runner.take_effect().is_none());
        let _next = record(&mut runner, &id, 10)?;
        assert!(matches!(
            runner.take_effect(),
            Some(Effect::RecordMedia { .. })
        ));
        Ok(())
    }
}
