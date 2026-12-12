use super::{ClosureNotice, Controller, Credentials, Request, Runner};
use crate::ControlError;
use rusterisk_api::calls::CallEvent;
use rusterisk_config::AppPermissions;
use std::collections::BTreeMap;
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Default)]
pub(super) struct Applications {
    streams: BTreeMap<String, mpsc::Sender<CallEvent>>,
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
            event = self.events.recv() => event,
            _ = self.shutdown.changed() => None,
        }
    }
}

impl Controller {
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
            .and_then(|routes| routes.app(&credentials.username))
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

    pub(super) fn open_app(
        &mut self,
        credentials: &Credentials,
    ) -> Result<mpsc::Receiver<CallEvent>, ControlError> {
        self.authorize_app(credentials)?;
        let (stream, receiver) = mpsc::channel(64);
        stream
            .try_send(CallEvent::Snapshot { calls: Vec::new() })
            .map_err(ControlError::queue)?;
        self.apps
            .streams
            .insert(credentials.username.clone(), stream);
        Ok(receiver)
    }
}
