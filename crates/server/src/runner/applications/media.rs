use super::{Controller, Credentials, LiveCall, Request, Runner};
use crate::CallKey;
use crate::{ControlError, Outcome};
use rusterisk_api::calls::{CallEvent, CallSide};
use rusterisk_api::calls::{CallId, MediaRequest};
use rusterisk_core::DtmfDigit;
use tokio::sync::oneshot;

impl Controller {
    pub(crate) async fn call_media(
        &self,
        credentials: Credentials,
        id: CallId,
        request: MediaRequest,
    ) -> Result<(), ControlError> {
        let (reply, receiver) = oneshot::channel();
        self.requests
            .try_send(Request::AppMedia {
                credentials,
                id,
                request,
                reply,
            })
            .map_err(ControlError::queue)?;
        self.receive(receiver).await.map(|_| ())
    }
}

impl Runner {
    pub(in crate::runner) fn app_media(
        &mut self,
        credentials: &Credentials,
        id: CallId,
        request: MediaRequest,
        now: u64,
    ) -> Result<Outcome, ControlError> {
        if !self.authorize_app(credentials)?.media {
            return Err(ControlError::Forbidden);
        }
        let key = (credentials.username.clone(), id);
        let call = self
            .apps
            .active
            .get(&key)
            .ok_or(ControlError::NotFound("Call not found"))?;
        if !self.media_permitted(&credentials.username, call) {
            return Err(ControlError::Forbidden);
        }
        if self
            .control
            .talking_bridge(call.binding.current())
            .is_none()
        {
            return Err(ControlError::Conflict("Call has no answering phone"));
        }
        let effects = match &request {
            MediaRequest::Hold { .. } | MediaRequest::Resume { .. } => 2,
            MediaRequest::SendDigits { .. }
            | MediaRequest::Play { .. }
            | MediaRequest::Record { .. }
            | MediaRequest::StopRecording { .. } => 1,
        };
        if self.effect_room() < effects {
            return Err(ControlError::Capacity);
        }
        let result = match request {
            MediaRequest::SendDigits { side, digits } => {
                let phone = self.control.participant(call.binding.current(), side)?;
                self.control.send_digits(
                    phone.id,
                    &digits,
                    rusterisk_core::DtmfTiming::new(0, 100, 100, 0)?,
                )?
            }
            MediaRequest::Play { side, sound } => {
                let phone = self.control.participant(call.binding.current(), side)?;
                self.control.play_sound(phone.id, sound)?
            }
            MediaRequest::Hold { side, sound } => {
                if !self.apps.listening(&credentials.username) {
                    return Err(ControlError::Conflict("A hold needs an open event stream"));
                }
                let root = call.binding.current().clone();
                let phone = self.control.participant(&root, side)?;
                let outcome = self.control.hold_phone(&phone, sound)?;
                self.note_hold(&key, &root);
                outcome
            }
            MediaRequest::Resume { side } => {
                let root = call.binding.current().clone();
                let phone = self.control.participant(&root, side)?;
                let outcome = self.control.resume_phone(&phone)?;
                self.note_hold(&key, &root);
                outcome
            }
            MediaRequest::Record { name } => {
                if self.recording_admissions.len() >= 64 || now.checked_add(5000).is_none() {
                    return Err(ControlError::Capacity);
                }
                self.control
                    .record_pair(call.binding.current(), call.binding.initial(), name)?
            }
            MediaRequest::StopRecording { name } => self
                .control
                .stop_recording_pair(call.binding.current(), &name)?,
        };
        Ok(result)
    }

    fn note_hold(&mut self, key: &(String, CallId), root: &CallKey) {
        let holding = self.control.pair_held(root);
        if let Some(call) = self.apps.active.get_mut(key) {
            call.holding = holding;
        }
    }

    /// Returns each held person whose app can no longer resume the call to the conversation.
    pub(in crate::runner) fn end_lost_holds(&mut self, now: u64) -> Result<(), ControlError> {
        // Both people need a gate and may need a stopped sound.
        while self.effect_room() >= 4 {
            let Some(id) = self.apps.lost_holds().next().cloned() else {
                break;
            };
            let Some(call) = self.apps.active.get_mut(&id) else {
                break;
            };
            call.holding = false;
            let root = call.binding.current().clone();
            let mut outcome = self.control.resume_pair(&root)?;
            self.publish(&mut outcome, now)?;
        }
        Ok(())
    }

    pub(super) fn app_media_setting(&self, app: &str) -> bool {
        self.config
            .phone_routes()
            .app(app)
            .is_some_and(|account| account.media)
    }

    fn media_permitted(&self, app: &str, call: &LiveCall) -> bool {
        let phone = self
            .control
            .phone_routes(call.binding.current())
            .is_ok_and(|routes| routes.app(app).is_some_and(|account| account.media));
        call.binding
            .media_permitted(phone, self.app_media_setting(app))
    }

    pub(in crate::runner) fn send_recording_result(
        &mut self,
        recipient: rusterisk_core::CallHandle,
        name: rusterisk_api::ChannelId,
        stored: bool,
        now: u64,
    ) {
        let Some(((app, id), live)) = self
            .apps
            .active
            .iter()
            .find(|(_, call)| call.binding.initial() == recipient)
        else {
            return;
        };
        if self.media_permitted(app, live) {
            let app = app.clone();
            let event = CallEvent::RecordingFinished {
                id: id.clone(),
                name,
                stored,
            };
            self.apps.send(&app, event, now);
        }
    }

    pub(in crate::runner) fn received_digit(
        &mut self,
        key: &CallKey,
        digit: DtmfDigit,
        duration_ms: u32,
        now: u64,
    ) {
        let Some(bridge) = self.control.talking_bridge(key) else {
            return;
        };
        let recipients = self
            .apps
            .active
            .iter()
            .filter_map(|((app, id), call)| {
                if self.control.talking_bridge(call.binding.current()) != Some(bridge)
                    || !self.media_permitted(app, call)
                {
                    return None;
                }
                let side = if call.binding.current() == key {
                    CallSide::Source
                } else {
                    CallSide::Destination
                };
                Some((
                    app.clone(),
                    CallEvent::Digit {
                        id: id.clone(),
                        side,
                        digit: digit.symbol(),
                        duration_ms,
                    },
                ))
            })
            .collect::<Vec<_>>();
        for (app, event) in recipients {
            self.apps.send(&app, event, now);
        }
    }
}
