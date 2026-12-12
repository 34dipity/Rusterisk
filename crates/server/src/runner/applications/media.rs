use super::{Controller, Credentials, Request, Runner};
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
        let call = self
            .apps
            .active
            .get(&(credentials.username.clone(), id))
            .ok_or(ControlError::NotFound("Call not found"))?;
        if !self.media_permitted(&credentials.username, &call.root) {
            return Err(ControlError::Forbidden);
        }
        if self.control.talking_bridge(&call.root).is_none() {
            return Err(ControlError::Conflict("Call has no answering phone"));
        }
        if self.effect_room() < 1 {
            return Err(ControlError::Capacity);
        }
        let result = match request {
            MediaRequest::SendDigits { side, digits } => {
                let phone = self.control.participant(&call.root, side)?;
                self.control.send_digits(
                    phone,
                    &digits,
                    rusterisk_core::DtmfTiming::new(0, 100, 100, 0)?,
                )?
            }
            MediaRequest::Play { side, sound } => {
                let phone = self.control.participant(&call.root, side)?;
                self.control.play_sound(phone, sound)?
            }
            MediaRequest::Record { name } => {
                if self.recording_admissions.len() >= 64 || now.checked_add(5000).is_none() {
                    return Err(ControlError::Capacity);
                }
                self.control.record_pair(&call.root, call.initial, name)?
            }
            MediaRequest::StopRecording { name } => {
                self.control.stop_recording_pair(&call.root, &name)?
            }
        };
        Ok(result)
    }

    fn media_permitted(&self, app: &str, root: &CallKey) -> bool {
        self.config
            .phone_routes()
            .app(app)
            .is_some_and(|account| account.media)
            && self
                .control
                .phone_routes(root)
                .is_ok_and(|routes| routes.app(app).is_some_and(|account| account.media))
    }

    pub(in crate::runner) fn recording_result(
        &self,
        signal: &crate::Signal,
    ) -> Option<(String, CallEvent)> {
        let crate::Signal::RecordingFinished {
            owner,
            token,
            result,
        } = signal
        else {
            return None;
        };
        let (recipient, name) = self.control.recording_call(owner, *token)?;
        let ((app, id), live) = self
            .apps
            .active
            .iter()
            .find(|(_, call)| call.initial == recipient)?;
        self.media_permitted(app, &live.root).then(|| {
            (
                app.clone(),
                CallEvent::RecordingFinished {
                    id: id.clone(),
                    name: name.clone(),
                    stored: result.is_ok(),
                },
            )
        })
    }

    pub(in crate::runner) fn received_digit(
        &mut self,
        key: &CallKey,
        digit: DtmfDigit,
        duration_ms: u32,
    ) {
        let Some(bridge) = self.control.talking_bridge(key) else {
            return;
        };
        let recipients = self
            .apps
            .active
            .iter()
            .filter_map(|((app, id), call)| {
                if self.control.talking_bridge(&call.root) != Some(bridge)
                    || !self.media_permitted(app, &call.root)
                {
                    return None;
                }
                let side = if call.root == *key {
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
            self.apps.send(&app, event);
        }
    }
}
