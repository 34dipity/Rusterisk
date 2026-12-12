use super::{CallKey, ChannelEntry, Control, ControlError, Effect, Outcome};
use rusterisk_api::{Channel, ChannelId, ChannelState};
use rusterisk_config::{Destination, PhoneRoutes};
use rusterisk_core::{
    Call, CallState, DialFailure, DialFork, DialForkError, DialForkOutcome, DialForkState,
    DialToken,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct DialBranches {
    pub token: DialToken,
    pub fork: DialFork,
    children: Vec<CallKey>,
    failure: DialFailure,
    destination: Option<Destination>,
    pub(super) parent: CallKey,
    bridge: Option<u64>,
}

pub(super) struct DialBranch {
    parent: CallKey,
    index: u8,
    token: DialToken,
}

pub(super) struct TransferPair {
    pub parent: CallKey,
    pub peer: CallKey,
    pub bridge: u64,
    pub token: DialToken,
}

fn failure(cause: u16) -> DialFailure {
    match cause {
        16 | 19 => DialFailure::NoAnswer,
        17 => DialFailure::Busy,
        34 => DialFailure::Congestion,
        _ => DialFailure::Unavailable,
    }
}

fn failure_status(failure: DialFailure) -> &'static str {
    match failure {
        DialFailure::Unavailable => "CHANUNAVAIL",
        DialFailure::Congestion => "CONGESTION",
        DialFailure::Busy => "BUSY",
        DialFailure::NoAnswer => "NOANSWER",
    }
}

fn fork_error(error: DialForkError) -> ControlError {
    match error {
        DialForkError::Capacity => ControlError::Capacity,
        DialForkError::Clock => ControlError::Adapter("Dial timer overflow".into()),
        DialForkError::Branch | DialForkError::Stale => {
            ControlError::Conflict("Dial branch changed")
        }
    }
}

impl Control {
    pub(crate) fn talking_bridge(&self, key: &CallKey) -> Option<u64> {
        let call = self.channels.by_key(key)?.call;
        (call.state() == CallState::Up)
            .then(|| call.bridge())
            .flatten()
    }

    pub(crate) fn call_progress(
        &self,
        root: &CallKey,
    ) -> Option<(rusterisk_api::calls::CallState, String)> {
        use rusterisk_api::calls::CallState as State;
        use rusterisk_core::MediaConnection;
        let entry = self.channels.by_key(root)?;
        if let Some(peer) = self.paired_peer(root) {
            let target = self.channels.by_key(&peer)?;
            let state = if entry.call.media_connection() == MediaConnection::Connected
                && target.call.media_connection() == MediaConnection::Connected
            {
                State::Connected
            } else {
                State::Answered
            };
            return Some((state, target.endpoint.clone()));
        }
        let dial = entry.dialplan.as_ref()?.dial.as_ref()?;
        let number = match dial.destination.as_ref()? {
            Destination::Local(number) => number,
            Destination::Trunk { .. } => &entry.snapshot.dialplan.exten,
        };
        let state = match dial.fork.state() {
            DialForkState::Dialing { .. } => State::Ringing,
            DialForkState::Bridged { winner } => {
                let peer = self
                    .channels
                    .by_key(dial.children.get(usize::from(winner))?)?;
                if dial.bridge.is_some()
                    && entry.call.media_connection() == MediaConnection::Connected
                    && peer.call.media_connection() == MediaConnection::Connected
                {
                    State::Connected
                } else {
                    State::Answered
                }
            }
            DialForkState::Ended => return None,
        };
        Some((state, number.clone()))
    }

    pub(super) fn transfer_dial_pair(
        &self,
        source: &CallKey,
    ) -> Result<TransferPair, ControlError> {
        let entry = self
            .channels
            .by_handle(source.handle())
            .ok_or(ControlError::NotFound("Transfer source not found"))?;
        let parent = if entry
            .dialplan
            .as_ref()
            .and_then(|frame| frame.dial.as_ref())
            .is_some()
        {
            source.clone()
        } else {
            self.dial_branch(source)
                .ok_or(ControlError::Unsupported)?
                .parent
        };
        let dial = self
            .channels
            .by_handle(parent.handle())
            .and_then(|entry| entry.dialplan.as_ref())
            .and_then(|frame| frame.dial.as_ref())
            .ok_or(ControlError::Unsupported)?;
        let DialForkState::Bridged { winner } = dial.fork.state() else {
            return Err(ControlError::Unsupported);
        };
        let peer = dial
            .children
            .get(usize::from(winner))
            .ok_or(ControlError::Unsupported)?
            .clone();
        if source != &parent && source != &peer {
            return Err(ControlError::Unsupported);
        }
        let bridge = dial.bridge.ok_or(ControlError::Unsupported)?;
        let mut members = 0;
        for (id, entry) in self.channels.iter() {
            if entry.call.state() != CallState::Ended && entry.call.bridge() == Some(bridge) {
                if !((id == &parent.id && entry.call.generation() == parent.generation)
                    || (id == &peer.id && entry.call.generation() == peer.generation))
                {
                    return Err(ControlError::Unsupported);
                }
                members += 1;
            }
        }
        if members != 2 {
            return Err(ControlError::Unsupported);
        }
        Ok(TransferPair {
            parent,
            peer,
            bridge,
            token: dial.token,
        })
    }

    pub(super) fn detach_transfer_dial(
        &mut self,
        pair: &TransferPair,
    ) -> Result<DialBranches, ControlError> {
        let frame = self
            .channels
            .by_handle_mut(pair.parent.handle())
            .and_then(|entry| entry.dialplan.as_mut())
            .ok_or(ControlError::Conflict("Transfer parent changed"))?;
        if !frame
            .dial
            .as_ref()
            .is_some_and(|dial| dial.token == pair.token && dial.bridge == Some(pair.bridge))
        {
            return Err(ControlError::Conflict("Transfer Dial changed"));
        }
        frame
            .dial
            .take()
            .ok_or(ControlError::Conflict("Transfer dial disappeared"))
    }

    pub(super) fn restore_dial(
        &mut self,
        mut dial: DialBranches,
        generation: u64,
    ) -> Result<Effect, ControlError> {
        let DialForkState::Bridged { winner } = dial.fork.state() else {
            return Err(ControlError::Conflict("Transfer pair changed"));
        };
        let peer = dial
            .children
            .get(usize::from(winner))
            .ok_or(ControlError::Conflict("Transfer peer disappeared"))?
            .clone();
        let parent = dial.parent.clone();
        let frame = self
            .channels
            .require_key_mut(&parent)?
            .dialplan
            .as_mut()
            .ok_or(ControlError::Conflict("Transfer parent changed"))?;
        dial.bridge = Some(generation);
        frame.dial = Some(dial);
        Ok(Effect::DialBridge {
            parent,
            generation,
            peer: Some(peer),
        })
    }

    pub(super) fn ring_dial_branch(&mut self, child: &CallKey) -> Result<Outcome, ControlError> {
        let mut outcome = Outcome::empty();
        let Some(branch) = self.dial_branch(child) else {
            return Ok(outcome);
        };
        outcome.append(self.transfer_dial_ringing(&branch.parent, branch.token));
        let entry = self
            .channels
            .by_handle_mut(branch.parent.handle())
            .ok_or(ControlError::NotFound("Channel not found"))?;
        let dialing = entry
            .dialplan
            .as_ref()
            .and_then(|frame| frame.dial.as_ref())
            .is_some_and(|dial| {
                dial.token == branch.token
                    && matches!(dial.fork.state(), DialForkState::Dialing { .. })
            });
        if dialing
            && matches!(
                entry.snapshot.state,
                ChannelState::Down | ChannelState::Ring
            )
        {
            entry.call = entry.call.apply(rusterisk_core::CallEvent::Ring).call();
            entry.snapshot.state = ChannelState::Ringing;
            outcome.effects.push(Effect::Ring { key: branch.parent });
        }
        Ok(outcome)
    }

    pub(crate) fn termination_budget(&self, id: &ChannelId) -> usize {
        let Ok(key) = self.key(id) else {
            return 2;
        };
        let mut discovered = BTreeSet::new();
        discovered.insert(key.clone());
        let mut pending = Vec::with_capacity(self.channels.len());
        pending.push(key);
        let mut effects = 0;
        while let Some(key) = pending.pop() {
            let Some(entry) = self.channels.by_handle(key.handle()) else {
                continue;
            };
            let managed_bridge = entry
                .call
                .bridge()
                .is_some_and(|token| self.bridges.values().any(|bridge| bridge.token == token));
            effects += 1 + usize::from(managed_bridge) + self.transfer_terminal_effects(&key);
            if let Some(peer) = self.paired_peer(&key) {
                effects += 1;
                if self.key(&peer.id).is_ok_and(|current| current == peer)
                    && discovered.insert(peer.clone())
                {
                    pending.push(peer);
                }
            }
            if let Some(dial) = entry
                .dialplan
                .as_ref()
                .and_then(|frame| frame.dial.as_ref())
            {
                effects += usize::from(dial.bridge.is_some());
                for child in &dial.children {
                    if self.key(&child.id).is_ok_and(|current| current == *child)
                        && discovered.insert(child.clone())
                    {
                        pending.push(child.clone());
                    }
                }
            }
            if let Some(branch) = self.dial_branch(&key) {
                let winner = self.channels.by_handle(branch.parent.handle())
                    .and_then(|entry| entry.dialplan.as_ref())
                    .and_then(|frame| frame.dial.as_ref())
                    .is_some_and(|dial| matches!(dial.fork.state(), DialForkState::Bridged { winner } if winner == branch.index));
                if winner && discovered.insert(branch.parent.clone()) {
                    pending.push(branch.parent);
                }
            }
        }
        effects
    }

    pub(super) fn dial_branch(&self, child: &CallKey) -> Option<DialBranch> {
        self.channels.iter().find_map(|(id, entry)| {
            let dial = entry.dialplan.as_ref()?.dial.as_ref()?;
            let index = dial.children.iter().position(|key| key == child)?;
            Some(DialBranch {
                parent: CallKey {
                    id: id.clone(),
                    generation: entry.call.generation(),
                },
                index: u8::try_from(index).ok()?,
                token: dial.token,
            })
        })
    }

    pub(super) fn failed_dial_branch(
        &mut self,
        branch: DialBranch,
        cause: u16,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let dial = self
            .channels
            .by_handle_mut(branch.parent.handle())
            .and_then(|entry| entry.dialplan.as_mut())
            .and_then(|frame| {
                if frame
                    .dial
                    .as_ref()
                    .is_some_and(|dial| dial.token == branch.token)
                {
                    frame.dial.take()
                } else {
                    None
                }
            });
        let Some(mut dial) = dial else {
            return Ok(Outcome::empty());
        };
        let expired = dial.fork.tick(now);
        let decision = if expired.outcome == DialForkOutcome::Continue {
            dial.failure = DialFailure::NoAnswer;
            Ok(expired)
        } else {
            dial.failure = dial.failure.combine(failure(cause));
            dial.fork
                .failed(branch.token, branch.index, now)
                .map_err(fork_error)
        };
        let result = match decision {
            Ok(decision) => self
                .release_dial(&dial, decision.release, timestamp)
                .map(|outcome| (decision.outcome, outcome)),
            Err(error) => Err(error),
        };
        let frame = self
            .channels
            .by_handle_mut(branch.parent.handle())
            .and_then(|entry| entry.dialplan.as_mut())
            .ok_or(ControlError::Conflict("Dial parent disappeared"))?;
        match result {
            Ok((DialForkOutcome::Continue, mut outcome)) => {
                if let Some(destination) = dial.destination {
                    outcome.append(self.number_failed(
                        &branch.parent,
                        destination,
                        dial.failure,
                        now,
                        timestamp,
                    )?);
                    return Ok(outcome);
                }
                if let Err(error) = frame.complete_dial(dial.token) {
                    frame.dial = Some(dial);
                    return Err(error);
                }
                self.channels
                    .by_handle_mut(branch.parent.handle())
                    .ok_or(ControlError::NotFound("Channel not found"))?
                    .variables
                    .insert("DIALSTATUS".into(), failure_status(dial.failure).into());
                outcome.append(self.transfer_dial_failed(&branch.parent, dial.token, dial.failure));
                Ok(outcome)
            }
            Ok((DialForkOutcome::Pending, outcome)) => {
                frame.dial = Some(dial);
                Ok(outcome)
            }
            Ok((DialForkOutcome::End, mut outcome)) => {
                frame.dial = Some(dial);
                outcome.append(self.end_at(&branch.parent.id, timestamp, 16, now)?);
                Ok(outcome)
            }
            Ok((DialForkOutcome::Connect { .. }, _)) => {
                frame.dial = Some(dial);
                Err(ControlError::Conflict("Failed branch cannot answer"))
            }
            Err(error) => {
                frame.dial = Some(dial);
                Err(error)
            }
        }
    }

    pub(super) fn answered_dial_branch(
        &mut self,
        branch: DialBranch,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let dial = self
            .channels
            .by_handle_mut(branch.parent.handle())
            .and_then(|entry| entry.dialplan.as_mut())
            .and_then(|frame| {
                if frame
                    .dial
                    .as_ref()
                    .is_some_and(|dial| dial.token == branch.token)
                {
                    frame.dial.take()
                } else {
                    None
                }
            });
        let Some(mut dial) = dial else {
            return Ok(Outcome::empty());
        };
        let result = dial
            .fork
            .answer(branch.token, branch.index, now)
            .map_err(fork_error)
            .and_then(|decision| {
                self.release_dial(&dial, decision.release, timestamp)
                    .map(|outcome| (decision.outcome, outcome))
            });
        let frame = self
            .channels
            .by_handle_mut(branch.parent.handle())
            .and_then(|entry| entry.dialplan.as_mut())
            .ok_or(ControlError::Conflict("Dial parent disappeared"))?;
        match result {
            Ok((DialForkOutcome::Pending, outcome)) => {
                frame.dial = Some(dial);
                Ok(outcome)
            }
            Ok((DialForkOutcome::Connect { .. }, mut outcome)) => {
                frame.dial = Some(dial);
                self.channels
                    .by_handle_mut(branch.parent.handle())
                    .ok_or(ControlError::NotFound("Channel not found"))?
                    .variables
                    .insert("DIALSTATUS".into(), "ANSWER".into());
                outcome.append(self.connect_dial(&branch.parent, now, timestamp)?);
                Ok(outcome)
            }
            Ok((DialForkOutcome::Continue, mut outcome)) => {
                if let Some(destination) = dial.destination {
                    outcome.append(self.number_failed(
                        &branch.parent,
                        destination,
                        DialFailure::NoAnswer,
                        now,
                        timestamp,
                    )?);
                    return Ok(outcome);
                }
                if let Err(error) = frame.complete_dial(dial.token) {
                    frame.dial = Some(dial);
                    return Err(error);
                }
                self.channels
                    .by_handle_mut(branch.parent.handle())
                    .ok_or(ControlError::NotFound("Channel not found"))?
                    .variables
                    .insert("DIALSTATUS".into(), "NOANSWER".into());
                Ok(outcome)
            }
            Ok((DialForkOutcome::End, _)) => {
                frame.dial = Some(dial);
                Err(ControlError::Conflict(
                    "Answer cannot end its dial operation",
                ))
            }
            Err(error) => {
                frame.dial = Some(dial);
                Err(error)
            }
        }
    }

    pub(super) fn connect_dial(
        &mut self,
        parent: &CallKey,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let Some(entry) = self.channels.by_handle(parent.handle()) else {
            return Ok(Outcome::empty());
        };
        let Some(dial) = entry
            .dialplan
            .as_ref()
            .and_then(|frame| frame.dial.as_ref())
        else {
            return Ok(Outcome::empty());
        };
        if dial.bridge.is_some() {
            return Ok(Outcome::empty());
        }
        let winner = match dial.fork.state() {
            DialForkState::Bridged { winner } => winner,
            DialForkState::Dialing { .. } | DialForkState::Ended => return Ok(Outcome::empty()),
        };
        let peer = dial
            .children
            .get(usize::from(winner))
            .ok_or(ControlError::Conflict("Dial winner is missing"))?
            .clone();
        let dial_token = dial.token;
        let mut outcome = Outcome::empty();
        if entry.call.state() != CallState::Up {
            outcome.effects.push(Effect::Answer {
                key: parent.clone(),
            });
            return Ok(outcome);
        }
        let parent_call = entry.call;
        let parent_caller = entry.snapshot.caller.clone();
        let peer_entry = self
            .channels
            .by_handle(peer.handle())
            .ok_or(ControlError::Conflict("Dial peer disappeared"))?;
        let peer_call = peer_entry.call;
        let peer_caller = peer_entry.snapshot.caller.clone();
        let token = self.generation()?;
        let parent_call = parent_call.join(token)?;
        let peer_call = peer_call.join(token)?;
        let parent_entry = self
            .channels
            .by_handle_mut(parent.handle())
            .ok_or(ControlError::NotFound("Channel not found"))?;
        parent_entry.call = parent_call;
        parent_entry.snapshot.connected = peer_caller;
        parent_entry
            .dialplan
            .as_mut()
            .and_then(|frame| frame.dial.as_mut())
            .ok_or(ControlError::Conflict("Dial operation disappeared"))?
            .bridge = Some(token);
        let peer_entry = self
            .channels
            .by_handle_mut(peer.handle())
            .ok_or(ControlError::NotFound("Channel not found"))?;
        peer_entry.call = peer_call;
        peer_entry.snapshot.connected = parent_caller;
        outcome.effects.push(Effect::DialBridge {
            parent: parent.clone(),
            generation: token,
            peer: Some(peer),
        });
        outcome.append(self.transfer_dial_answered(parent, dial_token, now, timestamp)?);
        Ok(outcome)
    }

    pub(crate) fn phone_routes(&self, parent: &CallKey) -> Result<&PhoneRoutes, ControlError> {
        self.channel_settings(&parent.id)?
            .native_profiles
            .as_ref()
            .and_then(crate::call_profiles::NativeProfileCatalog::phone_routes)
            .ok_or(ControlError::NotFound("Phone routes not found"))
    }

    pub(crate) fn ring_number(
        &mut self,
        parent: &CallKey,
        destination: Destination,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let token = DialToken::new(parent.generation, self.generation()?);
        let (mut dial, outcome) = match &destination {
            Destination::Local(number) => {
                let ring = self
                    .phone_routes(parent)?
                    .ring(number)
                    .ok_or(ControlError::NotFound("Number not found"))?;
                let targets = ring
                    .members
                    .iter()
                    .map(|number| format!("PJSIP/{number}"))
                    .collect::<Vec<_>>();
                self.begin_dial(parent, token, &targets, Some(ring.timeout), now, timestamp)?
            }
            Destination::Trunk { trunk, send } => self.begin_dial(
                parent,
                token,
                &[format!("PJSIP/{send}@{trunk}")],
                None,
                now,
                timestamp,
            )?,
        };
        let frame = self
            .channels
            .by_handle_mut(parent.handle())
            .and_then(|entry| entry.dialplan.as_mut())
            .ok_or(ControlError::Conflict("Call ended before ringing"))?;
        dial.destination = Some(destination);
        frame.dial = Some(dial);
        Ok(outcome)
    }

    pub(super) fn tick_numbers(
        &mut self,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let expired = self
            .channels
            .iter_mut()
            .filter_map(|(_, entry)| {
                let frame = entry.dialplan.as_mut()?;
                let dial = frame.dial.as_mut()?;
                let destination = dial.destination.as_mut()?;
                let decision = dial.fork.tick(now);
                if decision.outcome != DialForkOutcome::Continue {
                    return None;
                }
                let destination = destination.clone();
                Some((frame.dial.take()?, destination, decision.release))
            })
            .collect::<Vec<_>>();
        let mut outcome = Outcome::empty();
        for (dial, destination, release) in expired {
            outcome.append(self.release_dial(&dial, release, timestamp)?);
            outcome.append(self.number_failed(
                &dial.parent,
                destination,
                DialFailure::NoAnswer,
                now,
                timestamp,
            )?);
        }
        Ok(outcome)
    }

    fn number_failed(
        &mut self,
        parent: &CallKey,
        destination: Destination,
        failure: DialFailure,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let next = match destination {
            Destination::Local(number) => {
                let ring = self
                    .phone_routes(parent)?
                    .ring(&number)
                    .ok_or(ControlError::NotFound("Number not found"))?;
                match failure {
                    DialFailure::Busy => ring.busy.clone(),
                    DialFailure::NoAnswer => ring.no_answer.clone(),
                    DialFailure::Unavailable | DialFailure::Congestion => None,
                }
            }
            Destination::Trunk { .. } => None,
        };
        if let Some(number) = next {
            match self.ring_number(parent, Destination::Local(number), now, timestamp) {
                Err(ControlError::Capacity) => return self.end_at(&parent.id, timestamp, 34, now),
                result => return result,
            }
        }
        if let Some(reconnected) = self.recover_transfer(parent, failure, now, timestamp)? {
            return Ok(reconnected);
        }
        let cause = match failure {
            DialFailure::Busy => 17,
            DialFailure::NoAnswer => 19,
            DialFailure::Congestion => 34,
            DialFailure::Unavailable => 20,
        };
        self.end_at(&parent.id, timestamp, cause, now)
    }

    pub(super) fn begin_dial(
        &mut self,
        parent: &CallKey,
        token: DialToken,
        destinations: &[String],
        timeout: Option<u16>,
        now: u64,
        timestamp: &str,
    ) -> Result<(DialBranches, Outcome), ControlError> {
        if destinations.is_empty() || destinations.len() > 16 {
            return Err(ControlError::Capacity);
        }
        self.require_call_slots(destinations.len())?;
        for destination in destinations {
            let endpoint = super::endpoint_resource(destination)?;
            ChannelId::try_from(endpoint.to_owned())?;
        }
        let count = u8::try_from(destinations.len()).map_err(|_| ControlError::Capacity)?;
        self.generation
            .checked_add(u64::from(count))
            .ok_or(ControlError::Capacity)?;
        let fork = DialFork::new(
            token,
            count,
            now,
            timeout.map(|seconds| u32::from(seconds) * 1000),
        )
        .map_err(fork_error)?;
        let parent_entry = self
            .channels
            .by_handle(parent.handle())
            .ok_or(ControlError::NotFound("Channel not found"))?;
        let snapshot = parent_entry.snapshot.clone();
        let settings_generation = parent_entry.settings.generation();
        let mut children = Vec::with_capacity(destinations.len());
        let mut planned = Vec::with_capacity(destinations.len());
        let mut reserved = 0;
        for endpoint in destinations {
            let mut selected = None;
            for _ in 0..=self.capacity {
                let generation = self.call_generation(reserved)?;
                let id = ChannelId::try_from(format!("dial-{generation:016x}"))?;
                if !self.channels.contains_key(&id) {
                    selected = Some(CallKey { id, generation });
                    break;
                }
            }
            let resource = super::endpoint_resource(endpoint)?.to_owned();
            let key = selected.ok_or(ControlError::Capacity)?;
            reserved |= 1 << key.handle().slot();
            let capsule = self.native_capsule(&key, settings_generation, endpoint)?;
            planned.push((key, endpoint, resource, capsule));
        }
        let mut retained = Vec::with_capacity(planned.len());
        for plan in planned {
            match self.settings.retain(settings_generation) {
                Ok(reference) => retained.push((plan, reference)),
                Err(error) => {
                    return Err(self.release_settings(
                        retained.into_iter().map(|(_, reference)| reference),
                        error,
                    ))
                }
            }
        }
        let mut outcome = Outcome::empty();
        for ((key, endpoint, resource, capsule), settings) in retained {
            let id = key.id.clone();
            let generation = key.generation;
            let child = Channel {
                id: id.clone(),
                name: format!("{endpoint}-{generation:08x}"),
                state: ChannelState::Down,
                accountcode: snapshot.accountcode.clone(),
                caller: snapshot.caller.clone(),
                connected: snapshot.connected.clone(),
                dialplan: rusterisk_api::Dialplan {
                    context: snapshot.dialplan.context.clone(),
                    exten: snapshot.dialplan.exten.clone(),
                    priority: 1,
                    app_name: String::new(),
                    app_data: String::new(),
                },
                creationtime: timestamp.into(),
                language: snapshot.language.clone(),
                channelvars: None,
            };
            self.channels.insert(
                id,
                ChannelEntry {
                    kind: super::ChannelKind::Sip,
                    call: Call::outgoing(generation),
                    endpoint: resource,
                    snapshot: child,
                    arguments: Vec::new(),
                    deadline: None,
                    variables: BTreeMap::new(),
                    dtmf: None,
                    dialplan: Some(super::dialplan::DialplanFrame::dormant()),
                    media_tasks: rusterisk_core::MediaTasks::new(generation),
                    music: None,
                    settings,
                    route_override: None,
                    pending_native: Some(capsule),
                    pending_websocket: None,
                },
            )?;
            outcome.effects.push(Effect::Start {
                key: key.clone(),
                settings: settings_generation,
                endpoint: endpoint.clone(),
                caller: snapshot.caller.number.clone(),
            });
            outcome.history.push(super::CallHistoryEvent::Started {
                key: key.clone(),
                timestamp: timestamp.into(),
            });
            children.push(key);
        }
        self.transfer_dial_started(parent, token);
        Ok((
            DialBranches {
                token,
                fork,
                children,
                failure: DialFailure::Unavailable,
                destination: None,
                parent: parent.clone(),
                bridge: None,
            },
            outcome,
        ))
    }

    pub(super) fn release_dial(
        &mut self,
        dial: &DialBranches,
        release: u16,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let mut outcome = Outcome::empty();
        for (index, key) in dial.children.iter().enumerate() {
            if release & (1 << index) != 0 && self.key(&key.id).is_ok_and(|current| current == *key)
            {
                outcome.append(self.end(&key.id, timestamp, 16)?);
            }
        }
        Ok(outcome)
    }

    pub(super) fn cancel_dial(
        &mut self,
        dial: &mut DialBranches,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let release = dial.fork.cancel().release;
        let mut outcome = Outcome::empty();
        if let Some(generation) = dial.bridge.take() {
            outcome.effects.push(Effect::DialBridge {
                parent: dial.parent.clone(),
                generation,
                peer: None,
            });
        }
        outcome.append(self.release_dial(dial, release, timestamp)?);
        Ok(outcome)
    }
}
