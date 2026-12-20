use super::{ClosureNotice, Controller, Credentials, Request, Runner};
use crate::{CallKey, ControlError, Outcome};
use rusterisk_api::calls::{CallEvent, CallId, CallRequest, CallSnapshot, CallState};
use rusterisk_config::{AppPermissions, CallRoute, Destination};
use rusterisk_core::{
    CallBinding, DestinationAction, DestinationEvent, DestinationWait, OriginAction, OriginPermit,
    OriginRecord, OriginReservation, Wake,
};
use std::collections::{BTreeMap, VecDeque};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot, watch};

mod media;
#[cfg(test)]
mod origin_tests;

const REPLAY_LIMIT: usize = 1024;

struct PreparedCall {
    permit: OriginPermit<(String, CallId), CallRequest>,
    lifetime: watch::Sender<()>,
}

impl PreparedCall {
    fn is_for(&self, key: &(String, CallId)) -> bool {
        matches!(&self.permit, OriginPermit::Prepared { key: owner, .. } if owner == key)
    }
}

#[derive(Default)]
pub(super) struct Applications {
    streams: BTreeMap<String, mpsc::Sender<CallEvent>>,
    active: BTreeMap<(String, CallId), LiveCall>,
    preparing: Vec<PreparedCall>,
    saved: VecDeque<(String, SavedOrigin)>,
}

pub(crate) enum CallCommand {
    Get,
    Originate(CallRequest),
    Reserved {
        request: CallRequest,
        reservation: OriginReservation,
        permit: watch::Receiver<()>,
    },
    Choose(String),
}

pub(super) enum CallPreparation {
    Replay(CallSnapshot),
    Reserve(Option<super::StoragePort>, watch::Receiver<()>),
}

struct LiveCall {
    binding: CallBinding<CallKey>,
    snapshot: CallSnapshot,
    route: AppRoute,
    holding: bool,
}

impl LiveCall {
    fn new(root: CallKey, media: bool, snapshot: CallSnapshot, route: AppRoute) -> Self {
        Self {
            binding: CallBinding::new(root.handle(), root, media),
            snapshot,
            route,
            holding: false,
        }
    }

    fn snapshot_at(&self, now: u64, connected: bool) -> CallSnapshot {
        let mut snapshot = self.snapshot.clone();
        if let AppRoute::Waiting(pending) = &self.route {
            if pending.wait.fallback_time(now, connected).is_some() {
                pending.report_fallback(&mut snapshot);
            }
        }
        snapshot
    }
}

enum AppRoute {
    Originated,
    Waiting(PendingChoice),
    Chosen(String),
    Fallback,
}

struct PendingChoice {
    wait: DestinationWait,
    fallback: Destination,
}

impl PendingChoice {
    fn report_fallback(&self, snapshot: &mut CallSnapshot) {
        snapshot.state = CallState::Routing;
        snapshot.destination = Some(self.fallback.dialed().to_owned());
    }
}

fn started(call: &CallSnapshot) -> OriginRecord<(&str, &str), &CallSnapshot> {
    OriginRecord::Started {
        request: (call.from.as_str(), call.number.as_str()),
        result: call,
    }
}

enum SavedOrigin {
    Deferred { id: CallId, request: CallRequest },
    Finished(CallSnapshot),
}

impl SavedOrigin {
    fn id(&self) -> &CallId {
        match self {
            Self::Deferred { id, .. } => id,
            Self::Finished(call) => &call.id,
        }
    }
}

impl Applications {
    pub(super) fn release_abandoned_preparations(&mut self) {
        self.preparing.retain(|call| !call.lifetime.is_closed());
    }

    fn preparation(&self, key: &(String, CallId)) -> Option<&PreparedCall> {
        self.preparing.iter().find(|call| call.is_for(key))
    }

    fn prepare_origin(
        &mut self,
        key: (String, CallId),
        request: CallRequest,
        limit: usize,
    ) -> Result<watch::Receiver<()>, ControlError> {
        if self.preparing.len() >= limit {
            return Err(ControlError::Capacity);
        }
        let (lifetime, receipt) = watch::channel(());
        self.preparing.push(PreparedCall {
            permit: OriginPermit::Prepared { key, request },
            lifetime,
        });
        Ok(receipt)
    }

    fn cancel_preparation(&mut self, key: &(String, CallId)) {
        self.preparing.retain(|call| !call.is_for(key));
    }

    pub(super) fn cancel_preparations(&mut self) {
        self.preparing.clear();
    }

    fn saved(&self, id: &(String, CallId)) -> Option<&SavedOrigin> {
        self.saved
            .iter()
            .rev()
            .find_map(|(app, record)| (app == &id.0 && record.id() == &id.1).then_some(record))
    }

    fn remember(&mut self, app: &str, record: SavedOrigin) {
        if self.saved.len() == REPLAY_LIMIT {
            self.saved.pop_front();
        }
        self.saved.push_back((app.to_owned(), record));
    }

    fn forget_deferred(&mut self, key: &(String, CallId)) {
        self.saved.retain(|(app, receipt)| {
            app != &key.0 || !matches!(receipt, SavedOrigin::Deferred { id, .. } if id == &key.1)
        });
    }

    fn origin_action(
        &self,
        id: &(String, CallId),
        request: &CallRequest,
        reservation: OriginReservation,
    ) -> OriginAction<&CallSnapshot> {
        let record = match self.active.get(id) {
            Some(call) if matches!(call.route, AppRoute::Originated) => started(&call.snapshot),
            Some(_) => OriginRecord::Incoming,
            None => match self.saved(id) {
                None => OriginRecord::Missing,
                Some(SavedOrigin::Deferred { request, .. }) => {
                    OriginRecord::Deferred((request.from.as_str(), request.number.as_str()))
                }
                Some(SavedOrigin::Finished(call)) => started(call),
            },
        };
        record.decide(
            (request.from.as_str(), request.number.as_str()),
            reservation,
        )
    }

    fn replay_slots_used(&self) -> usize {
        self.saved.len()
            + self
                .active
                .values()
                .filter(|call| matches!(call.route, AppRoute::Originated))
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

    fn listening(&self, app: &str) -> bool {
        self.streams
            .get(app)
            .is_some_and(|stream| !stream.is_closed())
    }

    pub(super) fn wake(&self, admissions_paused: bool) -> Wake {
        self.active
            .iter()
            .filter_map(|((app, _), call)| {
                let AppRoute::Waiting(pending) = &call.route else {
                    return None;
                };
                let connected = self.listening(app);
                Some(pending.wait.wake_for_stream(connected, admissions_paused))
            })
            .chain(self.lost_holds().map(|_| Wake::Now))
            .fold(Wake::Idle, Wake::earliest)
    }

    // The calls with a held person whose app can no longer resume them.
    fn lost_holds(&self) -> impl Iterator<Item = &(String, CallId)> {
        self.active
            .iter()
            .filter(|((app, _), call)| call.holding && !self.listening(app))
            .map(|(id, _)| id)
    }

    pub(super) fn handoff(&mut self, previous: &CallKey, current: &CallKey) {
        for call in self.active.values_mut() {
            call.binding.handoff(previous, current);
        }
    }

    pub(super) fn refresh(
        &mut self,
        control: &crate::Control,
        now: u64,
    ) -> Result<(), ControlError> {
        let mut changed = Vec::new();
        for ((app, _), call) in &mut self.active {
            let Some((state, destination)) = control.call_progress(call.binding.current()) else {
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
            self.send(&app, CallEvent::Updated { call }, now);
        }
        let ended = self
            .active
            .iter()
            .filter(|(_, call)| !control.has_channel(call.binding.current()))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ended {
            if let Some(mut call) = self.active.remove(&id) {
                if let AppRoute::Waiting(pending) = &mut call.route {
                    if pending.wait.observe(0, DestinationEvent::Cancelled)
                        != DestinationAction::Ignore
                    {
                        return Err(ControlError::Conflict(
                            "Cancelled call selected a destination",
                        ));
                    }
                }
                call.snapshot.state = CallState::Ended;
                if matches!(call.route, AppRoute::Originated) {
                    self.remember(&id.0, SavedOrigin::Finished(call.snapshot.clone()));
                }
                self.send(
                    &id.0,
                    CallEvent::Updated {
                        call: call.snapshot,
                    },
                    now,
                );
            }
        }
        Ok(())
    }

    pub(super) fn reserve_offer(&self, route: &CallRoute) -> Option<mpsc::OwnedPermit<CallEvent>> {
        let app = &route.delegation.as_ref()?.name;
        self.streams.get(app)?.clone().try_reserve_owned().ok()
    }

    fn disconnect(&mut self, app: &str, now: u64) {
        if self.streams.remove(app).is_none() {
            return;
        }
        for ((name, _), call) in &mut self.active {
            let AppRoute::Waiting(pending) = &mut call.route else {
                continue;
            };
            if pending
                .wait
                .queue_for_closed_stream(now, name.as_str(), app)
            {
                pending.report_fallback(&mut call.snapshot);
            }
        }
    }

    pub(super) fn send(&mut self, app: &str, event: CallEvent, now: u64) -> bool {
        if self
            .streams
            .get(app)
            .is_some_and(|stream| stream.try_send(event).is_ok())
        {
            true
        } else {
            self.disconnect(app, now);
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
        let reserve = || self.requests.try_reserve().map_err(ControlError::queue);
        let (slot, command) = if let CallCommand::Originate(request) = command {
            let (reply, receiver) = oneshot::channel();
            self.requests
                .try_send(Request::PrepareCall {
                    credentials: credentials.clone(),
                    id: id.clone(),
                    request: request.clone(),
                    reply,
                })
                .map_err(ControlError::queue)?;
            let prepared = match self.receive(receiver).await? {
                CallPreparation::Replay(call) => return Ok(call),
                CallPreparation::Reserve(storage, permit) => (storage, permit),
            };
            let abandoned = self.closures.notice();
            let (storage, permit) = prepared;
            let slot = reserve()?;
            let mut reservation = OriginReservation::New;
            if let Some(port) = storage {
                if !port
                    .reserve_call(credentials.username.clone(), id.clone())
                    .await
                    .map_err(super::stored_recording_error)?
                {
                    reservation = OriginReservation::Existing;
                }
            }
            abandoned.dismiss();
            (
                slot,
                CallCommand::Reserved {
                    request,
                    reservation,
                    permit,
                },
            )
        } else {
            (reserve()?, command)
        };
        let (reply, receiver) = oneshot::channel();
        slot.send(Request::AppCall {
            command,
            credentials,
            id,
            reply,
        });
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
        let key = (credentials.username.clone(), id);
        let Some(call) = self.apps.active.get(&key) else {
            self.apps.cancel_preparation(&key);
            self.apps.forget_deferred(&key);
            return Ok(());
        };
        if self.effect_room() < self.control.termination_budget(&call.binding.current().id) {
            return Err(ControlError::Capacity);
        }
        let mut outcome = self
            .control
            .hangup(call.binding.current(), &super::timestamp(), now)?;
        self.apps.cancel_preparation(&key);
        self.publish(&mut outcome, now)
    }

    fn require_origin_room(&mut self, destination: &Destination) -> Result<(), ControlError> {
        if self.admissions_paused()
            || self.effect_room() == 0
            || (self.storage.is_none() && self.apps.replay_slots_used() >= REPLAY_LIMIT)
        {
            return Err(ControlError::Capacity);
        }
        let invitations = self
            .config
            .phone_routes()
            .invitations(destination)
            .ok_or(ControlError::Forbidden)?;
        self.control.require_call_slots(1 + invitations)
    }

    pub(super) fn prepare_call(
        &mut self,
        credentials: Credentials,
        id: CallId,
        request: CallRequest,
    ) -> Result<CallPreparation, ControlError> {
        self.authorize_app(&credentials)?;
        let key = (credentials.username, id);
        self.apps.release_abandoned_preparations();
        let pending = self.apps.preparation(&key);
        let reservation = pending.map_or(OriginReservation::New, |call| {
            call.permit.resolve(&key, &request, OriginReservation::New)
        });
        let existing = pending.map(|call| call.lifetime.subscribe());
        match self.apps.origin_action(&key, &request, reservation) {
            OriginAction::Conflict => {
                return Err(ControlError::Conflict("Call identifier already in use"))
            }
            OriginAction::Replay(call) => return Ok(CallPreparation::Replay(call.clone())),
            OriginAction::Dial => {
                let (destination, _) = self.origin_route(&key.0, &request)?;
                self.require_origin_room(&destination)?;
            }
        }
        let permit = match existing {
            Some(permit) => permit,
            None => self
                .apps
                .prepare_origin(key, request, self.requests.max_capacity())?,
        };
        Ok(CallPreparation::Reserve(
            self.storage.as_ref().map(|services| services.port.clone()),
            permit,
        ))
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
        let origin = match command {
            CallCommand::Get => {
                if self
                    .apps
                    .streams
                    .get(&id.0)
                    .is_some_and(mpsc::Sender::is_closed)
                {
                    self.apps.disconnect(&id.0, now);
                }
                None
            }
            CallCommand::Choose(destination) => {
                self.choose_destination(&id, destination, now)?;
                None
            }
            CallCommand::Originate(request) => Some((request, OriginReservation::New)),
            CallCommand::Reserved {
                request,
                reservation,
                permit,
            } => {
                let permission = match self.apps.preparation(&id) {
                    Some(call) if permit.same_channel(&call.lifetime.subscribe()) => &call.permit,
                    Some(_) | None => &OriginPermit::Cancelled,
                };
                let result = permission.resolve(&id, &request, reservation);
                Some((request, result))
            }
        };
        if let Some((request, reservation)) = origin {
            match self.apps.origin_action(&id, &request, reservation) {
                OriginAction::Replay(call) => return Ok(call.clone()),
                OriginAction::Conflict if reservation == OriginReservation::Cancelled => {
                    return Err(ControlError::Conflict("Call cancelled before dialing"))
                }
                OriginAction::Conflict => {
                    return Err(ControlError::Conflict("Call identifier already in use"))
                }
                OriginAction::Dial => self.originate(&id, request, now)?,
            }
        }
        self.apps
            .active
            .get(&id)
            .map(|call| call.snapshot_at(now, self.apps.streams.contains_key(&id.0)))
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
        let (destination, timeout) = self.origin_route(&id.0, &request)?;
        let admission = self.require_origin_room(&destination).and_then(|()| {
            self.control.call_origin(
                &request,
                Some(destination),
                timeout,
                now,
                &super::timestamp(),
            )
        });
        if matches!(admission, Err(ControlError::Capacity))
            && self.storage.is_some()
            && self.apps.saved(id).is_none()
        {
            self.apps.remember(
                &id.0,
                SavedOrigin::Deferred {
                    id: id.1.clone(),
                    request,
                },
            );
            return Err(ControlError::Capacity);
        }
        let (root, mut outcome) = admission?;
        self.apps.forget_deferred(id);
        let snapshot = CallSnapshot {
            id: id.1.clone(),
            from: request.from.clone(),
            number: request.number,
            caller: request.from,
            destination: None,
            state: CallState::Calling,
        };
        self.apps.active.insert(
            id.clone(),
            LiveCall::new(
                root,
                self.app_media_setting(&id.0),
                snapshot,
                AppRoute::Originated,
            ),
        );
        let call = self
            .apps
            .active
            .get(id)
            .ok_or(ControlError::NotFound("Call not found"))?
            .snapshot
            .clone();
        self.apps.send(&id.0, CallEvent::Updated { call }, now);
        self.publish(&mut outcome, now)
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
        if matches!(&call.route, AppRoute::Chosen(number) if number == &destination) {
            return Ok(());
        }
        let routes = self.control.phone_routes(call.binding.current())?;
        let line = (call.snapshot.number == destination)
            .then(|| routes.lookup(&call.snapshot.from, &destination))
            .flatten()
            .map(|route| route.destination)
            .filter(|dialed| matches!(dialed, Destination::Trunk { .. }));
        let permitted = routes.ring(&destination).is_some()
            && routes
                .app(&id.0)
                .is_some_and(|app| app.destinations.contains(&destination));
        let choice = line
            .or_else(|| permitted.then_some(Destination::Local(destination)))
            .ok_or(ControlError::Forbidden)?;
        self.settle_destinations(now)?;
        self.resolve_destination(id, Some(choice), now)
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
        let Some(delegation) = route.delegation else {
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
        let media_at_start = self.app_media_setting(&application);
        let connected = offer.is_some();
        let outcome = if let Some(permit) = offer {
            permit.send(CallEvent::Incoming {
                call: snapshot.clone(),
            });
            Outcome::empty()
        } else {
            self.apps.disconnect(&application, now);
            self.control
                .ring_number(key, route.destination.clone(), now, timestamp)?
        };
        let route = if connected {
            AppRoute::Waiting(PendingChoice {
                wait: DestinationWait::new(now, delegation.timeout),
                fallback: route.destination,
            })
        } else {
            AppRoute::Fallback
        };
        self.apps.active.insert(
            (application, id),
            LiveCall::new(key.clone(), media_at_start, snapshot, route),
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
                let AppRoute::Waiting(pending) = &mut call.route else {
                    return None;
                };
                pending
                    .wait
                    .queue_fallback_if_due(now, self.apps.streams.contains_key(&id.0))
                    .then(|| id.clone())
            })
            .collect::<Vec<_>>();
        for id in expired {
            self.resolve_destination(&id, None, now)?;
        }
        Ok(())
    }

    fn resolve_destination(
        &mut self,
        id: &(String, CallId),
        choice: Option<Destination>,
        now: u64,
    ) -> Result<(), ControlError> {
        let paused = self.admissions_paused();
        let room = self.effect_room();
        let call = self
            .apps
            .active
            .get_mut(id)
            .ok_or(ControlError::NotFound("Call not found"))?;
        let AppRoute::Waiting(pending) = &mut call.route else {
            return Err(ControlError::Conflict("Destination already decided"));
        };
        let (destination, since) = match &choice {
            Some(destination) => {
                if pending.wait.fallback_queued() {
                    return Err(ControlError::Conflict("Destination already decided"));
                }
                let invitations = self
                    .control
                    .phone_routes(call.binding.current())?
                    .invitations(destination)
                    .ok_or(ControlError::NotFound("Number not found"))?;
                if paused || room < invitations {
                    return Err(ControlError::Capacity);
                }
                self.control.require_call_slots(invitations)?;
                if pending.wait.observe(now, DestinationEvent::Choice) != DestinationAction::Accept
                {
                    return Err(ControlError::Conflict("Destination already decided"));
                }
                (destination.clone(), now)
            }
            None if paused => {
                if call.snapshot.state != CallState::Routing {
                    pending.report_fallback(&mut call.snapshot);
                    let call = call.snapshot.clone();
                    self.apps.send(&id.0, CallEvent::Updated { call }, now);
                }
                return Ok(());
            }
            None => {
                let since = pending
                    .wait
                    .take_fallback()
                    .ok_or(ControlError::Conflict("No fallback is ready"))?;
                (pending.fallback.clone(), since)
            }
        };
        call.route = choice.map_or(AppRoute::Fallback, |choice| {
            AppRoute::Chosen(choice.dialed().to_owned())
        });
        let mut outcome = self.control.forward_since(
            call.binding.current(),
            destination,
            since,
            now,
            &super::timestamp(),
            room,
        )?;
        self.publish(&mut outcome, now)
    }
}
