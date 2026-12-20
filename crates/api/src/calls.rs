use crate::{is_valid_resource_id, InvalidId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
mod operations;
pub use operations::{openapi, CallOperation};

#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String")]
#[schemars(extend("minLength" = 1, "maxLength" = 128, "pattern" = "^[a-zA-Z0-9._-]+$", "not" = {"pattern": "^[.]{1,2}$"}))]
pub struct CallId(String);

impl TryFrom<String> for CallId {
    type Error = InvalidId;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_valid_resource_id(&value) {
            return Err(InvalidId);
        }
        Ok(Self(value))
    }
}

impl CallId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallRequest {
    pub from: String,
    pub number: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChooseDestination {
    pub destination: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    AwaitingDestination,
    Calling,
    Routing,
    Ringing,
    Answered,
    Connected,
    Ended,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CallSnapshot {
    pub id: CallId,
    pub from: String,
    pub caller: String,
    pub number: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    pub state: CallState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum CallEvent {
    Snapshot {
        calls: Vec<CallSnapshot>,
    },
    Incoming {
        call: CallSnapshot,
    },
    Updated {
        call: CallSnapshot,
    },
    RecordingFinished {
        id: CallId,
        name: crate::ChannelId,
        stored: bool,
    },
    Digit {
        id: CallId,
        side: CallSide,
        digit: char,
        duration_ms: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallSide {
    Source,
    Destination,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum MediaRequest {
    SendDigits {
        side: CallSide,
        #[schemars(extend("minLength" = 1, "maxLength" = 32, "pattern" = "^[0-9A-D*#]+$"))]
        digits: String,
    },
    Play {
        side: CallSide,
        sound: crate::SoundId,
    },
    /// Separates one person from the conversation until `resume` or the end of the event stream.
    Hold {
        side: CallSide,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<crate::SoundId>,
    },
    Resume {
        side: CallSide,
    },
    Record {
        name: crate::ChannelId,
    },
    StopRecording {
        name: crate::ChannelId,
    },
}
