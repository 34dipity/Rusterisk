use super::{Controller, Credentials, Request, Runner};
use crate::ControlError;
use rusterisk_api::ChannelId;
use serde_json::{to_value, Value};
use tokio::sync::oneshot;

pub(crate) enum Target {
    Runtime,
    Capabilities,
    Endpoints,
    Endpoint(ChannelId),
    Channels,
    Channel(ChannelId),
    Extension { context: String, extension: String },
}

impl Controller {
    pub(crate) async fn diagnose(
        &self,
        credentials: Credentials,
        origin: Option<String>,
        target: Target,
    ) -> Result<Value, ControlError> {
        let (reply, response) = oneshot::channel();
        self.requests
            .try_send(Request::Diagnose {
                credentials,
                origin,
                target,
                reply,
            })
            .map_err(ControlError::queue)?;
        self.receive(response).await
    }
}

impl Runner {
    pub(super) fn diagnose(&self, target: Target) -> Result<Value, ControlError> {
        Ok(match target {
            Target::Capabilities => to_value(capabilities())?,
            Target::Runtime => {
                let activity = self.activity.snapshot(self.control.call_slots());
                to_value(rusterisk_api::diagnosis::RuntimeObservation {
                    version: env!("CARGO_PKG_VERSION").into(),
                    startup_time: self.startup_time.clone(),
                    call_slots: Some(activity.call_slots),
                    control: activity.control,
                    media: activity.media,
                    signaling: activity.signaling,
                    storage: None,
                })?
            }
            Target::Endpoints => to_value(self.control.diagnose_endpoints()?)?,
            Target::Endpoint(id) => to_value(self.control.diagnose_endpoint(id.as_str())?)?,
            Target::Channels => to_value(self.control.diagnose_channels()?)?,
            Target::Channel(id) => to_value(self.control.diagnose_channel(&id)?)?,
            Target::Extension { context, extension } => {
                to_value(self.control.diagnose_extension(context, extension)?)?
            }
        })
    }
}

fn capabilities() -> rusterisk_api::capabilities::Capabilities {
    use rusterisk_api::{
        calls::CallOperation,
        capabilities::{Capabilities, OperationCapability, VerifiedCallPath},
    };
    let profile = |path: &str, condition: &str| VerifiedCallPath {
        path: path.into(),
        signaling: "SIP over UDP".into(),
        media: "RTP".into(),
        codec: "PCMU".into(),
        conditions: Vec::from(["Local test peers".into(), condition.into()]),
    };
    Capabilities {
        reference: rusterisk_api::REFERENCE_VERSION.into(),
        operations: CallOperation::ALL
            .into_iter()
            .map(|operation| OperationCapability {
                operation: operation.id().into(),
                call_verified: false,
            })
            .collect(),
        verified_call_paths: Vec::from([
            profile(
                "registered_extensions",
                "Two registered phones on extensions 101 and 102",
            ),
            profile(
                "incoming_sip_trunk",
                "Authenticated trunk to a registered phone by dialed number",
            ),
            profile(
                "outgoing_sip_trunk",
                "Registered phone to a static trunk contact with an explicit destination number",
            ),
        ]),
    }
}
