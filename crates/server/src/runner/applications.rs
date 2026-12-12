use super::{ClosureNotice, Controller, Credentials, Request, Runner};
use crate::{CallKey, ControlError, Outcome};
use rusterisk_api::calls::{CallEvent, CallId, CallRequest, CallSnapshot, CallState};
use rusterisk_config::{AppPermissions, CallRoute, Destination};
use rusterisk_core::{DestinationAction, DestinationEvent, DestinationWait, Wake};
use std::collections::{BTreeMap, VecDeque};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot, watch};

mod media;

const REPLAY_LIMIT: usize = 1024;

#[derive(Default)]
pub(super) struct Applications {
    streams: BTreeMap<String, mpsc::Sender<CallEvent>>,
    active: BTreeMap<(String, CallId), LiveCall>,
    finished: VecDeque<(String, CallSnapshot)>,
}

pub(crate) enum CallCommand {
    Get,
    Originate(CallRequest),
    Replay(CallRequest),
    Choose(String),
}

struct LiveCall {
    request: Option<CallRequest>,
    choice: Option<String>,
    root: CallKey,
    snapshot: CallSnapshot,
    pending: Option<PendingChoice>,
}

struct PendingChoice {
    wait: DestinationWait,
    fallback: String,
}

impl PendingChoice {
    // A completed wait stays pending only until its fallback invitations fit.
    fn fallback_queued(&self) -> bool {
        self.wait.wake() == Wake::Idle
    }

    fn wake(&self) -> Wake {
        if self.fallback_queued() {
            Wake::Now
        } else {
            self.wait.wake()
        }
    }
}

impl Applications {
    fn finished(&self, id: &(String, CallId)) -> Option<&CallSnapshot> {
        self.finished
            .iter()
            .rev()
            .find_map(|(app, call)| (app == &id.0 && call.id == id.1).then_some(call))
    }

    fn replay_slots_used(&self) -> usize {
        self.finished.len()
            + self
                .active
                .values()
                .filter(|call| call.request.is_some())
                .count()
    }

    pub(super) fn reload(
        &mut self,
        current: &rusterisk_config::Config,
        replacement: &rusterisk_config::Config,
    ) {
        self.streams.retain(|name, _| {
            let prior = current.phone_routes().app(name);
            let next = replacement.phone_routes().app(name);
            next.is_some() && prior == next
        });
    }

    pub(super) fn wake(&self) -> Wake {
        self.active
            .values()
            .filter_map(|call| call.pending.as_ref())
            .fold(Wake::Idle, |wake, request| wake.earliest(request.wake()))
    }

    pub(super) fn refresh(
        &mut self,
        control: &crate::Control,
        handoffs: &[(CallKey, CallKey)],
    ) -> Result<(), ControlError> {
        for (previous, current) in handoffs {
            for call in self
                .active
                .values_mut()
                .filter(|call| call.root == *previous)
            {
                call.root = current.clone();
            }
        }
        let mut changed = Vec::new();
        for ((app, _), call) in &mut self.active {
            let Some((state, destination)) = control.call_progress(&call.root) else {
                continue;
            };
            if call.snapshot.state != state
                || call.snapshot.destination.as_ref() != Some(&destination)
            {
                call.snapshot.state = state;
                call.snapshot.destination = Some(destination);
                changed.push((app.clone(), call.snapshot.clone()));
            }
        }
        for (app, call) in changed {
            self.send(&app, CallEvent::Updated { call });
        }
        let ended = self
            .active
            .iter()
            .filter(|(_, call)| !control.has_channel(&call.root))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ended {
            if let Some(mut call) = self.active.remove(&id) {
                if let Some(mut pending) = call.pending.take() {
                    if pending.wait.observe(0, DestinationEvent::Cancelled)
                        != DestinationAction::Ignore
                    {
                        return Err(ControlError::Conflict(
                            "Cancelled call selected a destination",
                        ));
                    }
                }
                call.snapshot.state = CallState::Ended;
                if call.request.is_some() {
                    if self.finished.len() == REPLAY_LIMIT {
                        self.finished.pop_front();
                    }
                    self.finished
                        .push_back((id.0.clone(), call.snapshot.clone()));
                }
                self.send(
                    &id.0,
                    CallEvent::Updated {
                        call: call.snapshot,
                    },
                );
            }
        }
        Ok(())
    }

    pub(super) fn reserve_offer(&self, route: &CallRoute) -> Option<mpsc::OwnedPermit<CallEvent>> {
        let app = &route.delegation.as_ref()?.name;
        self.streams.get(app)?.clone().try_reserve_owned().ok()
    }

    pub(super) fn send(&mut self, app: &str, event: CallEvent) -> bool {
        if self
            .streams
            .get(app)
            .is_some_and(|stream| stream.try_send(event).is_ok())
        {
            true
        } else {
            self.streams.remove(app);
            false
        }
    }
}

pub(crate) struct AppStream {
    events: mpsc::Receiver<CallEvent>,
    shutdown: watch::Receiver<bool>,
    _closure: ClosureNotice,
}

impl AppStream {
    pub(crate) async fn next(&mut self) -> Option<CallEvent> {
        if *self.shutdown.borrow() {
            return None;
        }
        tokio::select! {
            event = self.events.recv() => event.filter(|_| !self.events.is_closed() && !*self.shutdown.borrow()),
            _ = self.shutdown.changed() => None,
        }
    }
}

impl Controller {
    pub(crate) async fn end_call(
        &self,
        credentials: Credentials,
        id: CallId,
    ) -> Result<(), ControlError> {
        let (reply, receiver) = oneshot::channel();
        self.requests
            .try_send(Request::EndCall {
                credentials,
                id,
                reply,
            })
            .map_err(ControlError::queue)?;
        self.receive(receiver).await
    }

    pub(crate) async fn request_call(
        &self,
        credentials: Credentials,
        id: CallId,
        command: CallCommand,
    ) -> Result<CallSnapshot, ControlError> {
        let mut command = command;
        if let CallCommand::Originate(request) = &command {
            let (reply, receiver) = oneshot::channel();
            self.requests
                .try_send(Request::PrepareCall {
                    credentials: credentials.clone(),
                    id: id.clone(),
                    request: request.clone(),
                    reply,
                })
                .map_err(ControlError::queue)?;
            if let Some(port) = self.receive(receiver).await? {
                if !port
                    .reserve_call(credentials.username.clone(), id.clone())
                    .await
                    .map_err(super::stored_recording_error)?
                {
                    command = CallCommand::Replay(request.clone());
                }
            }
        }
        let (reply, receiver) = oneshot::channel();
        self.requests
            .try_send(Request::AppCall {
                command,
                credentials,
                id,
                reply,
            })
            .map_err(ControlError::queue)?;
        self.receive(receiver).await
    }

    pub(crate) async fn app_events(
        &self,
        credentials: Credentials,
    ) -> Result<AppStream, ControlError> {
        let (reply, receiver) = oneshot::channel();
        self.requests
            .try_send(Request::AppEvents { credentials, reply })
            .map_err(ControlError::queue)?;
        Ok(AppStream {
            events: self.receive(receiver).await?,
            shutdown: self.shutdown_signal(),
            _closure: self.closures.notice(),
        })
    }
}

impl Runner {
    fn authorize_app(&self, credentials: &Credentials) -> Result<&AppPermissions, ControlError> {
        self.config
            .phone_routes()
            .app(&credentials.username)
            .filter(|app| {
                bool::from(
                    app.password
                        .expose()
                        .as_bytes()
                        .ct_eq(credentials.password.as_bytes()),
                )
            })
            .ok_or(ControlError::Unauthorized)
    }

    pub(super) fn end_app_call(
        &mut self,
        credentials: &Credentials,
        id: CallId,
        now: u64,
    ) -> Result<(), ControlError> {
        self.authorize_app(credentials)?;
        let Some(call) = self.apps.active.get(&(credentials.username.clone(), id)) else {
            return Ok(());
        };
        if self.effect_room() < self.control.termination_budget(&call.root.id) {
            return Err(ControlError::Capacity);
        }
        let mut outcome = self.control.hangup(&call.root, &super::timestamp(), now)?;
        self.publish(&mut outcome)
    }

    pub(super) fn prepare_call(
        &self,
        credentials: &Credentials,
        id: CallId,
        request: &CallRequest,
    ) -> Result<Option<super::StoragePort>, ControlError> {
        self.authorize_app(credentials)?;
        let key = (credentials.username.clone(), id);
        if !self.apps.active.contains_key(&key) && self.apps.finished(&key).is_none() {
            self.origin_route(&key.0, request)?;
        }
        Ok(self.storage.as_ref().map(|services| services.port.clone()))
    }

    pub(super) fn app_call(
        &mut self,
        credentials: &Credentials,
        id: CallId,
        command: CallCommand,
        now: u64,
    ) -> Result<CallSnapshot, ControlError> {
        self.authorize_app(credentials)?;
        let id = (credentials.username.clone(), id);
        let replay = matches!(command, CallCommand::Replay(_));
        match command {
            CallCommand::Get => {}
            CallCommand::Choose(destination) => self.choose_destination(&id, destination, now)?,
            CallCommand::Originate(request) | CallCommand::Replay(request) => {
                if let Some(call) = self.apps.finished(&id) {
                    return if call.from == request.from && call.number == request.number {
                        Ok(call.clone())
                    } else {
                        Err(ControlError::Conflict("Call identifier already in use"))
                    };
                }
                if replay && !self.apps.active.contains_key(&id) {
                    return Err(ControlError::Conflict("Call identifier already used"));
                }
                self.originate(&id, request, now)?;
            }
        }
        self.apps
            .active
            .get(&id)
            .map(|call| call.snapshot.clone())
            .ok_or(ControlError::NotFound("Call not found"))
    }

    fn origin_route(
        &self,
        name: &str,
        request: &CallRequest,
    ) -> Result<(Destination, u16), ControlError> {
        let routes = self.config.phone_routes();
        let app = routes.app(name).ok_or(ControlError::Forbidden)?;
        if !app.originate_from.contains(&request.from)
            || !app.destinations.contains(&request.number)
        {
            return Err(ControlError::Forbidden);
        }
        let destination = routes
            .lookup(&request.from, &request.number)
            .filter(|route| route.delegation.is_none())
            .ok_or(ControlError::Forbidden)?
            .destination;
        let origin = routes.ring(&request.from).ok_or(ControlError::Forbidden)?;
        Ok((destination, origin.timeout))
    }

    fn originate(
        &mut self,
        id: &(String, CallId),
        request: CallRequest,
        now: u64,
    ) -> Result<(), ControlError> {
        if let Some(call) = self.apps.active.get(id) {
            return if call.request.as_ref() == Some(&request) {
                Ok(())
            } else {
                Err(ControlError::Conflict("Call identifier already in use"))
            };
        }
        let (destination, timeout) = self.origin_route(&id.0, &request)?;
        if self.admissions_paused()
            || self.effect_room() == 0
            || (self.storage.is_none() && self.apps.replay_slots_used() >= REPLAY_LIMIT)
        {
            return Err(ControlError::Capacity);
        }
        let (root, mut outcome) = self.control.call_origin(
            &request,
            Some(destination),
            timeout,
            now,
            &super::timestamp(),
        )?;
        let snapshot = CallSnapshot {
            id: id.1.clone(),
            from: request.from.clone(),
            number: request.number.clone(),
            caller: request.from.clone(),
            destination: None,
            state: CallState::Calling,
        };
        self.apps.active.insert(
            id.clone(),
            LiveCall {
                root,
                snapshot,
                request: Some(request),
                choice: None,
                pending: None,
            },
        );
        let call = self
            .apps
            .active
            .get(id)
            .ok_or(ControlError::NotFound("Call not found"))?
            .snapshot
            .clone();
        self.apps.send(&id.0, CallEvent::Updated { call });
        self.publish(&mut outcome)
    }

    fn choose_destination(
        &mut self,
        id: &(String, CallId),
        destination: String,
        now: u64,
    ) -> Result<(), ControlError> {
        let call = self
            .apps
            .active
            .get(id)
            .ok_or(ControlError::NotFound("Call not found"))?;
        if call.choice.as_ref() == Some(&destination) {
            return Ok(());
        }
        let routes = self.control.phone_routes(&call.root)?;
        let invitations = routes
            .ring(&destination)
            .ok_or(ControlError::Forbidden)?
            .members
            .len();
        if !routes
            .app(&id.0)
            .is_some_and(|app| app.destinations.contains(&destination))
        {
            return Err(ControlError::Forbidden);
        }
        if self.admissions_paused() || !self.effects_flowing() {
            return Err(ControlError::Capacity);
        }
        self.settle_destinations(now)?;
        if self.effect_room() < invitations {
            return Err(ControlError::Capacity);
        }
        self.resolve_destination(id, Some(destination), now)
    }

    fn app_snapshot(&self, credentials: &Credentials) -> Result<CallEvent, ControlError> {
        self.authorize_app(credentials)?;
        let calls = self
            .apps
            .active
            .iter()
            .filter(|((name, _), _)| name == &credentials.username)
            .map(|(_, call)| call.snapshot.clone())
            .collect();
        Ok(CallEvent::Snapshot { calls })
    }

    pub(super) fn subscribe_app(
        &mut self,
        credentials: Credentials,
        reply: oneshot::Sender<Result<mpsc::Receiver<CallEvent>, ControlError>>,
    ) {
        let (stream, receiver) = mpsc::channel(64);
        let subscription = self.app_snapshot(&credentials).and_then(|snapshot| {
            stream.try_send(snapshot).map_err(ControlError::queue)?;
            Ok(receiver)
        });
        let ready = subscription.is_ok();
        if reply.send(subscription).is_err() {
            tracing::debug!("Call event receiver disconnected");
        } else if ready {
            self.apps.streams.insert(credentials.username, stream);
        }
    }
}

impl Runner {
    pub(super) fn route_call(
        &mut self,
        key: &CallKey,
        source: String,
        route: CallRoute,
        offer: Option<mpsc::OwnedPermit<CallEvent>>,
        now: u64,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let (Some(delegation), Destination::Local(fallback)) =
            (route.delegation, &route.destination)
        else {
            return self
                .control
                .ring_number(key, route.destination, now, timestamp);
        };
        let id = CallId::try_from(uuid::Uuid::new_v4().to_string())?;
        let channel = self.control.channel(&key.id)?;
        let snapshot = CallSnapshot {
            id: id.clone(),
            from: source,
            caller: channel.caller.clone(),
            number: channel.number.clone(),
            state: CallState::AwaitingDestination,
            destination: None,
        };
        let application = delegation.name;
        let connected = offer.is_some();
        let outcome = if let Some(permit) = offer {
            permit.send(CallEvent::Incoming {
                call: snapshot.clone(),
            });
            Outcome::empty()
        } else {
            self.apps.streams.remove(&application);
            self.control
                .ring_number(key, route.destination.clone(), now, timestamp)?
        };
        self.apps.active.insert(
            (application, id),
            LiveCall {
                request: None,
                choice: None,
                root: key.clone(),
                snapshot,
                pending: connected.then(|| PendingChoice {
                    wait: DestinationWait::new(now, delegation.timeout),
                    fallback: fallback.clone(),
                }),
            },
        );
        Ok(outcome)
    }

    pub(super) fn settle_destinations(&mut self, now: u64) -> Result<(), ControlError> {
        self.apps.streams.retain(|_, stream| !stream.is_closed());
        let expired = self
            .apps
            .active
            .iter_mut()
            .filter_map(|(id, call)| {
                let pending = call.pending.as_mut()?;
                let event = if self.apps.streams.contains_key(&id.0) {
                    DestinationEvent::Tick
                } else {
                    DestinationEvent::Disconnected
                };
                (pending.fallback_queued()
                    || pending.wait.observe(now, event) == DestinationAction::Fallback)
                    .then(|| (id.clone(), call.root.clone(), pending.fallback.clone()))
            })
            .collect::<Vec<_>>();
        for (id, root, fallback) in expired {
            let invitations = self
                .control
                .phone_routes(&root)?
                .ring(&fallback)
                .ok_or(ControlError::NotFound("Number not found"))?
                .members
                .len();
            if invitations <= self.effect_room() {
                self.resolve_destination(&id, None, now)?;
            }
        }
        Ok(())
    }

    fn resolve_destination(
        &mut self,
        id: &(String, CallId),
        choice: Option<String>,
        now: u64,
    ) -> Result<(), ControlError> {
        let call = self
            .apps
            .active
            .get_mut(id)
            .ok_or(ControlError::NotFound("Call not found"))?;
        if choice.is_some()
            && call
                .pending
                .as_ref()
                .is_some_and(PendingChoice::fallback_queued)
        {
            return Err(ControlError::Conflict("Destination already decided"));
        }
        let mut pending = call
            .pending
            .take()
            .ok_or(ControlError::Conflict("Destination already decided"))?;
        let destination = match choice {
            Some(number)
                if pending.wait.observe(now, DestinationEvent::Choice)
                    == DestinationAction::Accept =>
            {
                call.choice = Some(number.clone());
                number
            }
            Some(_) | None => pending.fallback,
        };
        let key = call.root.clone();
        let timestamp = super::timestamp();
        let mut outcome = match self.control.ring_number(
            &key,
            Destination::Local(destination.clone()),
            now,
            &timestamp,
        ) {
            Ok(started) => {
                call.snapshot.destination = Some(destination);
                call.snapshot.state = CallState::Ringing;
                let call = call.snapshot.clone();
                self.apps.send(&id.0, CallEvent::Updated { call });
                started
            }
            Err(ControlError::Capacity) => self.control.hangup(&key, &timestamp, now)?,
            Err(error) => return Err(error),
        };
        self.publish(&mut outcome)
    }
}
