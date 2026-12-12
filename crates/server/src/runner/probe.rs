use super::{calls, timestamp, Runner};
use crate::{Action, CallKey, ControlError, Milestone, Signal};
use rusterisk_api::calls::CallRequest;
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProbeState {
    Calling,
    Answered,
    Ended(u16),
}

pub(crate) struct ProbeLease {
    pub key: CallKey,
    pub progress: watch::Receiver<ProbeState>,
    _closure: super::ClosureNotice,
}

impl super::Controller {
    pub(crate) async fn start_probe(
        &self,
        credentials: super::Credentials,
        origin: Option<String>,
        number: String,
        seconds: u16,
    ) -> Result<ProbeLease, ControlError> {
        let (reply, response) = tokio::sync::oneshot::channel();
        self.requests
            .try_send(super::Request::Probe {
                credentials,
                origin,
                number,
                seconds,
                reply,
            })
            .map_err(ControlError::queue)?;
        let (key, progress) = self.receive(response).await?;
        Ok(ProbeLease {
            key,
            progress,
            _closure: self.closures.notice(),
        })
    }
}

impl Runner {
    pub(super) fn probe(
        &mut self,
        number: &str,
        seconds: u16,
        now: u64,
    ) -> Result<(CallKey, watch::Receiver<ProbeState>), ControlError> {
        if !self
            .config
            .phone_routes()
            .and_then(|routes| routes.ring(number))
            .is_some_and(|ring| matches!(&ring.members[..], [phone] if phone == number))
        {
            return Err(ControlError::NotFound("Unknown extension"));
        }
        if self.admissions_paused() || self.effect_room() == 0 {
            return Err(ControlError::Capacity);
        }
        let request = CallRequest {
            from: number.to_owned(),
            number: String::new(),
        };
        let (key, mut outcome) =
            self.control
                .call_origin(&request, None, seconds, now, &timestamp())?;
        let (sender, progress) = watch::channel(ProbeState::Calling);
        self.records.insert(calls::PROBE, key.clone(), sender)?;
        self.publish(&mut outcome)?;
        Ok((key, progress))
    }

    pub(super) fn probe_signal(&self, signal: &Signal) {
        let (key, progress) = if let Signal::Milestone {
            key,
            milestone: Milestone::Answered,
        } = signal
        {
            (key, ProbeState::Answered)
        } else if let Signal::Terminated { key, cause } = signal {
            (key, ProbeState::Ended(*cause))
        } else {
            return;
        };
        if let Some(sender) = self.records.get(calls::PROBE, key) {
            sender.send_if_modified(|state| std::mem::replace(state, progress) != progress);
        }
    }

    pub(super) fn release_probes(&mut self, now: u64) -> Result<(), ControlError> {
        self.records
            .retain(calls::PROBE, |key, _| self.control.has_channel(key));
        let closed: Vec<_> = self
            .records
            .iter(calls::PROBE)
            .filter_map(|(key, progress)| progress.is_closed().then_some(key.clone()))
            .collect();
        for key in closed {
            let action = Action::Hangup(key.id.clone());
            if self.effect_room() < self.control.effect_budget(&action) {
                break;
            }
            self.records.remove(calls::PROBE, &key);
            let mut outcome = self.control.apply(action, &timestamp(), now)?;
            self.publish(&mut outcome)?;
        }
        Ok(())
    }
}
