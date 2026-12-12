use super::{CallKey, Control, ControlError, Effect, Outcome};
use rusterisk_core::{
    DialFailure, DialplanToken, Transfer, TransferDecision, TransferOutcome, TransferToken,
};
use rusterisk_sip::{DialogRefer, ReferFailure, ReferKey, ReferProgress};

pub(super) struct ActiveTransfer {
    source: CallKey,
    reference: ReferKey,
    survivor: CallKey,
    state: Transfer,
    stage: Stage,
    original: Option<super::dial::DialBranches>,
}

enum Stage {
    HandedOff,
    Dialing(DialplanToken),
}

fn rejected(source: CallKey, refer: ReferKey, failure: ReferFailure) -> Outcome {
    let mut outcome = Outcome::empty();
    outcome.effects.push(Effect::RejectRefer {
        source,
        refer,
        failure,
    });
    outcome
}

fn failed(
    source: CallKey,
    refer: ReferKey,
    token: TransferToken,
    failure: ReferFailure,
) -> Outcome {
    let mut outcome = Outcome::empty();
    outcome.effects.push(Effect::ReferProgress {
        source,
        refer,
        token,
        progress: ReferProgress::Failed(failure),
    });
    outcome
}

fn refer_failure(failure: DialFailure) -> ReferFailure {
    match failure {
        DialFailure::Busy => ReferFailure::Busy,
        DialFailure::NoAnswer => ReferFailure::Timeout,
        DialFailure::Congestion | DialFailure::Unavailable => ReferFailure::Unavailable,
    }
}

impl Control {
    pub(super) fn blind_transfer(
        &mut self,
        source: CallKey,
        refer: DialogRefer,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let reference = refer.key();
        let Some(entry) = self.channels.by_key(&source) else {
            return Ok(rejected(source, reference, ReferFailure::NotFound));
        };
        if !matches!(entry.kind, super::ChannelKind::Sip)
            || entry.endpoint != refer.authority().endpoint()
        {
            return Ok(rejected(source, reference, ReferFailure::Forbidden));
        }
        let pair = match self.transfer_dial_pair(&source) {
            Ok(pair) => pair,
            Err(ControlError::Unsupported) => {
                return Ok(rejected(source, reference, ReferFailure::Unsupported))
            }
            Err(error) => return Err(error),
        };
        if self.transfers.len() >= self.capacity {
            return Ok(rejected(source, reference, ReferFailure::Unavailable));
        }
        let survivor = if pair.parent == source {
            pair.peer.clone()
        } else {
            pair.parent.clone()
        };
        let context = entry
            .variables
            .get("TRANSFER_CONTEXT")
            .filter(|value| !value.is_empty())
            .map(String::as_str)
            .unwrap_or_else(|| refer.authority().context());
        let extension = refer.target().extension();
        if entry.dialplan.is_none() {
            return Err(ControlError::Conflict("Transfer settings unavailable"));
        }
        let generation = entry.route_generation();
        let settings = self.settings.get(generation)?;
        let numbers = settings
            .native_profiles
            .as_ref()
            .and_then(crate::call_profiles::NativeProfileCatalog::phone_routes);
        let destination = numbers
            .and_then(|routes| routes.lookup(&entry.endpoint, extension))
            .map(|route| route.destination);
        let found = destination.is_some()
            || numbers.is_none()
                && context.len() <= 128
                && extension.len() <= 128
                && !context
                    .chars()
                    .chain(extension.chars())
                    .any(char::is_control)
                && settings.routes.position(context, extension, 1).is_some();
        let (context, extension, source_call) =
            (context.to_owned(), extension.to_owned(), entry.call);
        let token = match self.generation() {
            Ok(generation) => TransferToken::new(generation),
            Err(ControlError::Capacity) => {
                return Ok(rejected(source, reference, ReferFailure::Unavailable))
            }
            Err(error) => return Err(error),
        };
        if !found {
            return Ok(failed(source, reference, token, ReferFailure::NotFound));
        }
        let survivor_call = self
            .channels
            .by_handle(survivor.handle())
            .ok_or(ControlError::Conflict("Transfer survivor changed"))?
            .call;
        let decision = match Transfer::begin(token, source_call, survivor_call) {
            Ok(decision) => decision,
            Err(_) => return Ok(rejected(source, reference, ReferFailure::Declined)),
        };
        if decision.release_bridge != pair.bridge {
            return Err(ControlError::Conflict("Transfer bridge changed"));
        }
        let original = self.detach_transfer_dial(&pair)?;
        self.channels
            .by_handle_mut(source.handle())
            .ok_or(ControlError::NotFound("Transfer source disappeared"))?
            .call = decision.transferor;
        let surviving = self.channels.require_key_mut(&survivor)?;
        if surviving.route_generation() != generation {
            let retained = if surviving.settings.generation() == generation {
                None
            } else {
                Some(self.settings.retain(generation)?)
            };
            let previous = std::mem::replace(&mut surviving.route_override, retained);
            if let Some(previous) = previous {
                self.settings.release(previous)?;
            }
        }
        surviving.call = decision.transferee;
        self.transfers.insert(
            token,
            ActiveTransfer {
                source: source.clone(),
                reference,
                survivor: survivor.clone(),
                state: decision.transfer,
                stage: Stage::HandedOff,
                original: destination.is_some().then_some(original),
            },
        );
        let mut outcome = Outcome::empty();
        outcome.effects.push(Effect::ReferProgress {
            source: source.clone(),
            refer: reference,
            token,
            progress: ReferProgress::Trying,
        });
        if destination.is_some() && pair.parent != survivor {
            outcome
                .handoffs
                .push((pair.parent.clone(), survivor.clone()));
        }
        outcome.effects.push(Effect::DialBridge {
            parent: pair.parent,
            generation: pair.bridge,
            peer: None,
        });
        if let Some(destination) = destination {
            match self.ring_number(&survivor, destination, now, timestamp) {
                Ok(started) => {
                    outcome.effects.push(Effect::ReferProgress {
                        source,
                        refer: reference,
                        token,
                        progress: ReferProgress::HandedOff,
                    });
                    outcome.append(started);
                }
                Err(_) => {
                    let reconnected = self
                        .recover_transfer(&survivor, DialFailure::Unavailable, now, timestamp)?
                        .ok_or(ControlError::Conflict("Original call disappeared"))?;
                    outcome.append(reconnected);
                }
            }
            return Ok(outcome);
        }
        outcome.append(self.end_at(&source.id, timestamp, 16, now)?);
        let entry = self
            .channels
            .by_handle_mut(survivor.handle())
            .ok_or(ControlError::Conflict("Transfer survivor changed"))?;
        entry.snapshot.dialplan.context = context;
        entry.snapshot.dialplan.exten = extension;
        entry.snapshot.dialplan.priority = 1;
        entry.snapshot.dialplan.app_name.clear();
        entry.snapshot.dialplan.app_data.clear();
        entry.dialplan = Some(super::DialplanFrame::dormant());
        match self.start_bound_dialplan(&survivor, now, timestamp) {
            Ok(started) => {
                outcome.effects.push(Effect::ReferProgress {
                    source,
                    refer: reference,
                    token,
                    progress: ReferProgress::HandedOff,
                });
                outcome.append(started);
            }
            Err(_) => {
                outcome.append(self.finish_transfer(
                    token,
                    TransferOutcome::Failed,
                    ReferProgress::Failed(ReferFailure::Unavailable),
                ));
                if self
                    .channels
                    .by_handle(survivor.handle())
                    .is_some_and(|entry| entry.call.generation() == survivor.generation)
                {
                    outcome.append(self.end_at(&survivor.id, timestamp, 21, now)?);
                }
            }
        }
        Ok(outcome)
    }

    pub(super) fn recover_transfer(
        &mut self,
        survivor: &CallKey,
        failure: DialFailure,
        now: u64,
        timestamp: &str,
    ) -> Result<Option<Outcome>, ControlError> {
        let Some((&token, transfer)) = self
            .transfers
            .iter()
            .find(|(_, transfer)| transfer.survivor == *survivor && transfer.original.is_some())
        else {
            return Ok(None);
        };
        if self.channels.by_key(&transfer.source).is_none() {
            let mut outcome = self.finish_transfer(
                token,
                TransferOutcome::Failed,
                ReferProgress::Failed(refer_failure(failure)),
            );
            outcome.append(self.end_at(&survivor.id, timestamp, 16, now)?);
            return Ok(Some(outcome));
        }
        let bridge = self.generation()?;
        let mut transfer = self
            .transfers
            .remove(&token)
            .ok_or(ControlError::Conflict("Transfer disappeared"))?;
        let original = transfer
            .original
            .take()
            .ok_or(ControlError::Conflict("Original call disappeared"))?;
        let source_call = self.channels.require_key_mut(&transfer.source)?.call;
        let survivor_call = self.channels.require_key_mut(survivor)?.call;
        let (source_call, survivor_call) = transfer
            .state
            .recover(token, bridge, source_call, survivor_call)
            .ok_or(ControlError::Conflict("Transfer participants changed"))?;
        self.channels.require_key_mut(&transfer.source)?.call = source_call;
        self.channels.require_key_mut(survivor)?.call = survivor_call;
        let mut outcome = failed(
            transfer.source,
            transfer.reference,
            token,
            refer_failure(failure),
        );
        if original.parent != *survivor {
            outcome
                .handoffs
                .push((survivor.clone(), original.parent.clone()));
        }
        outcome.effects.push(self.restore_dial(original, bridge)?);
        Ok(Some(outcome))
    }

    pub(super) fn transfer_dial_started(&mut self, parent: &CallKey, token: DialplanToken) {
        for transfer in self.transfers.values_mut() {
            if transfer.survivor == *parent
                && (transfer.original.is_some() || matches!(transfer.stage, Stage::HandedOff))
            {
                transfer.stage = Stage::Dialing(token);
            }
        }
    }

    fn transfer_for_dial(&self, parent: &CallKey, dial: DialplanToken) -> Option<TransferToken> {
        self.transfers.iter().find_map(|(token, transfer)| {
            (transfer.survivor == *parent
                && matches!(transfer.stage, Stage::Dialing(current) if current == dial))
            .then_some(*token)
        })
    }

    pub(super) fn transfer_dial_ringing(&self, parent: &CallKey, dial: DialplanToken) -> Outcome {
        let mut outcome = Outcome::empty();
        if let Some(transfer) = self
            .transfer_for_dial(parent, dial)
            .and_then(|token| self.transfers.get(&token).map(|transfer| (token, transfer)))
        {
            outcome.effects.push(Effect::ReferProgress {
                source: transfer.1.source.clone(),
                refer: transfer.1.reference,
                token: transfer.0,
                progress: ReferProgress::Ringing,
            });
        }
        outcome
    }

    pub(super) fn transfer_dial_answered(
        &mut self,
        parent: &CallKey,
        dial: DialplanToken,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let Some(token) = self.transfer_for_dial(parent, dial) else {
            return Ok(Outcome::empty());
        };
        let source = self
            .transfers
            .get(&token)
            .map(|transfer| transfer.source.clone())
            .filter(|key| self.channels.by_key(key).is_some());
        let mut outcome =
            self.finish_transfer(token, TransferOutcome::Succeeded, ReferProgress::Answered);
        if let Some(source) = source {
            outcome.append(self.end_at(&source.id, timestamp, 16, now)?);
        }
        Ok(outcome)
    }

    pub(super) fn transfer_dial_failed(
        &mut self,
        parent: &CallKey,
        dial: DialplanToken,
        failure: DialFailure,
    ) -> Outcome {
        let failure = refer_failure(failure);
        self.transfer_for_dial(parent, dial)
            .map_or_else(Outcome::empty, |token| {
                self.finish_transfer(
                    token,
                    TransferOutcome::Failed,
                    ReferProgress::Failed(failure),
                )
            })
    }

    fn finish_transfer(
        &mut self,
        token: TransferToken,
        result: TransferOutcome,
        progress: ReferProgress,
    ) -> Outcome {
        let Some(transfer) = self.transfers.get_mut(&token) else {
            return Outcome::empty();
        };
        let decision = transfer.state.finish(token, result);
        self.apply_transfer_decision(decision, progress)
    }

    fn apply_transfer_decision(
        &mut self,
        decision: TransferDecision,
        progress: ReferProgress,
    ) -> Outcome {
        let mut outcome = Outcome::empty();
        if let TransferDecision::Finished { release, .. } = decision {
            if let Some(transfer) = self.transfers.remove(&release) {
                outcome.effects.push(Effect::ReferProgress {
                    source: transfer.source,
                    refer: transfer.reference,
                    token: release,
                    progress,
                });
            }
        }
        outcome
    }

    pub(super) fn end_transfer_participant(
        &mut self,
        key: &CallKey,
        timestamp: &str,
        now: u64,
    ) -> Result<Outcome, ControlError> {
        let Some((token, transfer)) = self
            .transfers
            .iter_mut()
            .find(|(_, transfer)| transfer.survivor == *key)
        else {
            return Ok(Outcome::empty());
        };
        let source = transfer.source.clone();
        let decision = transfer.state.participant_ended(*token, key.generation);
        let mut outcome =
            self.apply_transfer_decision(decision, ReferProgress::Failed(ReferFailure::Cancelled));
        if self.channels.by_key(&source).is_some() {
            outcome.append(self.end_at(&source.id, timestamp, 16, now)?);
        }
        Ok(outcome)
    }

    pub(super) fn transfer_terminal_effects(&self, key: &CallKey) -> usize {
        self.transfers
            .values()
            .filter(|transfer| transfer.survivor == *key)
            .map(|transfer| 1 + usize::from(self.channels.by_key(&transfer.source).is_some()))
            .sum()
    }
}
