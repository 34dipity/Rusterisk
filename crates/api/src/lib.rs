use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
pub mod calls;
pub use calls::openapi;
pub mod capabilities;
pub mod diagnosis;
mod external_rtp;
mod external_stream;
pub mod history;
pub use external_stream::{AudioSocketTarget, InvalidAudioSocketSession, InvalidAudioSocketTarget};
mod media_commands;
mod media_event_parse;
mod media_events;
pub use media_event_parse::MediaEventError;
mod websocket_media_options;
pub use media_events::{MediaEvent, MediaFormat};
pub use websocket_media_options::WebSocketMediaOptions;
mod media_uri;
mod playback_options;
mod sound_id;
pub use media_commands::{MediaCommand, MediaCommandError, MediaControlFormat, MediaDirection};
pub use sound_id::{InvalidSoundId, SoundId};
mod recording_options;
mod recording_policy;
pub use external_rtp::{ExternalRtpTarget, InvalidExternalRtpTarget, StaticRtpCodec};
pub use media_uri::{InvalidMediaUri, MediaUri};
pub use playback_options::{InvalidPlaybackOption, PlaybackMilliseconds, PlaybackOptions};
pub use recording_options::{
    InvalidRecordingOption, RecordingOptions, RecordingSeconds, RecordingTermination,
};
pub use recording_policy::{InvalidRecordingIfExists, RecordingIfExists};

pub mod observation;
mod rtp_observation;
pub mod test_call;
pub use rtp_observation::{
    PeerReception, PeerReportSource, RtpObservation, ServerPacketCounts, ServerPacketSource,
};

pub const REFERENCE_VERSION: &str = "22.9.0";

#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
pub struct ChannelId(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidId;

impl std::fmt::Display for InvalidId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("identifier must contain 1 through 128 ASCII letters, digits, dots, underscores, or hyphens")
    }
}

impl std::error::Error for InvalidId {}

pub fn is_valid_resource_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

impl TryFrom<String> for ChannelId {
    type Error = InvalidId;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !is_valid_resource_id(&value) {
            return Err(InvalidId);
        }
        Ok(Self(value))
    }
}

impl From<ChannelId> for String {
    fn from(value: ChannelId) -> Self {
        value.0
    }
}

impl ChannelId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ChannelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ChannelState {
    Down,
    Rsrved,
    OffHook,
    Dialing,
    Ring,
    Ringing,
    Up,
    Busy,
    #[serde(rename = "Dialing Offhook")]
    DialingOffhook,
    #[serde(rename = "Pre-ring")]
    PreRing,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Caller {
    pub name: String,
    pub number: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Dialplan {
    pub context: String,
    pub exten: String,
    pub priority: i32,
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub app_data: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub state: ChannelState,
    pub accountcode: String,
    pub caller: Caller,
    pub connected: Caller,
    pub dialplan: Dialplan,
    pub creationtime: String,
    pub language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channelvars: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Bridge")]
pub struct Bridge<Id = ChannelId> {
    pub id: Id,
    pub technology: String,
    pub bridge_type: String,
    pub bridge_class: String,
    pub creator: String,
    pub name: String,
    pub channels: Vec<ChannelId>,
    pub creationtime: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_mode: Option<BridgeVideoMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_source_id: Option<ChannelId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BridgeVideoMode {
    None,
    Talker,
    Sfu,
    Single,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Endpoint {
    pub technology: String,
    pub resource: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<EndpointState>,
    pub channel_ids: Vec<ChannelId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EndpointState {
    Unknown,
    Offline,
    Online,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Playback")]
pub struct Playback<Id = ChannelId> {
    pub id: Id,
    pub media_uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_media_uri: Option<String>,
    pub target_uri: String,
    pub language: String,
    pub state: PlaybackState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackState {
    Queued,
    Playing,
    Continuing,
    Paused,
    Stopped,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "LiveRecording")]
pub struct LiveRecording<Id = String> {
    pub name: Id,
    pub format: String,
    pub state: RecordingState,
    pub target_uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talking_duration: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub silence_duration: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RecordingState {
    Queued,
    Recording,
    Paused,
    Done,
    Failed,
    Canceled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "StoredRecording")]
pub struct StoredRecording<Id = String> {
    pub name: Id,
    pub format: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sound {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub formats: Vec<SoundFormat>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SoundFormat {
    pub language: String,
    pub format: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApiError {
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

impl Method {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Put => "put",
            Self::Delete => "delete",
        }
    }
    pub const fn upper(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Operation {
    pub id: &'static str,
    pub method: Method,
    pub path: &'static str,
    pub response: &'static str,
    pub success_status: u16,
    pub parameters: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagementOperation {
    CallHistory,
    ArchiveRecording,
    ReleaseRecording,
    Capabilities,
    ReloadConfiguration,
    ChannelRtpObservation,
    DiagnoseExtension,
    ListEndpoints,
    DiagnoseEndpoint,
    ListChannels,
    DiagnoseChannel,
    DiagnoseRuntime,
    TestCall,
}

const HTTP_OK: u16 = 200;
const HTTP_NO_CONTENT: u16 = 204;

impl ManagementOperation {
    pub const fn metadata(self) -> &'static Operation {
        match self {
            Self::Capabilities => &Operation {
                id: "capabilities.get",
                method: Method::Get,
                path: "/rusterisk/capabilities",
                response: "Capabilities",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::CallHistory => &Operation {
                id: "history.list",
                method: Method::Get,
                path: "/rusterisk/call-history",
                response: "CallHistoryPage",
                success_status: HTTP_OK,
                parameters: &["limit", "cursor"],
            },
            Self::ArchiveRecording => &Operation {
                id: "recordings.archive",
                method: Method::Get,
                path: "/rusterisk/recordings/{recordingName}/archive",
                response: "binary",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::ReleaseRecording => &Operation {
                id: "recordings.release",
                method: Method::Delete,
                path: "/rusterisk/recordings/{recordingName}/archive",
                response: "void",
                success_status: HTTP_NO_CONTENT,
                parameters: &["If-Match!"],
            },
            Self::ReloadConfiguration => &Operation {
                id: "configuration.reload",
                method: Method::Post,
                path: "/rusterisk/configuration/reload",
                response: "void",
                success_status: HTTP_NO_CONTENT,
                parameters: &[],
            },
            Self::ChannelRtpObservation => &Operation {
                id: "channels.rtpObservation",
                method: Method::Get,
                path: "/rusterisk/channels/{channelId}/rtp-statistics",
                response: "RtpObservation",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::DiagnoseExtension => &Operation {
                id: "diagnostics.extension",
                method: Method::Get,
                path: "/rusterisk/diagnostics/extensions/{from}/{number}",
                response: "RouteDiagnosis",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::ListEndpoints => &Operation {
                id: "diagnostics.listEndpoints",
                method: Method::Get,
                path: "/rusterisk/diagnostics/endpoints",
                response: "EndpointDiagnosis[]",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::DiagnoseEndpoint => &Operation {
                id: "diagnostics.diagnoseEndpoint",
                method: Method::Get,
                path: "/rusterisk/diagnostics/endpoints/{resource}",
                response: "EndpointDiagnosis",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::ListChannels => &Operation {
                id: "diagnostics.listChannels",
                method: Method::Get,
                path: "/rusterisk/diagnostics/channels",
                response: "ChannelDiagnosis[]",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::DiagnoseChannel => &Operation {
                id: "diagnostics.channel",
                method: Method::Get,
                path: "/rusterisk/diagnostics/channels/{channelId}",
                response: "ChannelDiagnosis",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::DiagnoseRuntime => &Operation {
                id: "diagnostics.runtime",
                method: Method::Get,
                path: "/rusterisk/diagnostics/runtime",
                response: "RuntimeObservation",
                success_status: HTTP_OK,
                parameters: &[],
            },
            Self::TestCall => &Operation {
                id: "testCalls.probe",
                method: Method::Post,
                path: test_call::PATH,
                response: "TestCallResult",
                success_status: HTTP_OK,
                parameters: &["deadline_seconds"],
            },
        }
    }
}

pub const MANAGEMENT_OPERATIONS: &[ManagementOperation] = &[
    ManagementOperation::ReloadConfiguration,
    ManagementOperation::ChannelRtpObservation,
    ManagementOperation::DiagnoseExtension,
    ManagementOperation::ListEndpoints,
    ManagementOperation::DiagnoseEndpoint,
    ManagementOperation::ListChannels,
    ManagementOperation::DiagnoseChannel,
    ManagementOperation::DiagnoseRuntime,
    ManagementOperation::TestCall,
    ManagementOperation::Capabilities,
    ManagementOperation::CallHistory,
    ManagementOperation::ArchiveRecording,
    ManagementOperation::ReleaseRecording,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterKind {
    String,
    Integer,
}

impl Operation {
    pub fn parameter_kind(&self, name: &str) -> Option<ParameterKind> {
        if !self
            .parameters
            .iter()
            .any(|parameter| parameter.trim_end_matches('!') == name)
        {
            return None;
        }
        Some(match name {
            "limit" | "deadline_seconds" => ParameterKind::Integer,
            _ => ParameterKind::String,
        })
    }

    pub fn matches(&self, method: &str, path: &str) -> bool {
        if self.method.upper() != method {
            return false;
        }
        let mut actual = path.split('/');
        for expected in self.path.split('/') {
            let Some(segment) = actual.next() else {
                return false;
            };
            if expected.starts_with('{') && expected.ends_with('}') {
                if segment.is_empty() {
                    return false;
                }
            } else if expected != segment {
                return false;
            }
        }
        actual.next().is_none()
    }
}

fn management_schemas() -> Value {
    let mut settings = schemars::generate::SchemaSettings::draft2020_12();
    settings.definitions_path = "/components/schemas".into();
    let mut generator = settings.into_generator();
    let _observation = generator.subschema_for::<observation::WatchRecord>();
    let _route_diagnosis = generator.subschema_for::<diagnosis::RouteDiagnosis>();
    let _history = generator.subschema_for::<history::CallHistoryPage>();
    let _runtime_observation = generator.subschema_for::<diagnosis::RuntimeObservation>();
    let _runtime_activity = generator.subschema_for::<diagnosis::RuntimeActivity>();
    let _endpoint_diagnosis = generator.subschema_for::<diagnosis::EndpointDiagnosis>();
    let _channel_diagnosis = generator.subschema_for::<diagnosis::ChannelDiagnosis>();
    let _rtp = generator.subschema_for::<RtpObservation>();
    let _test_call = generator.subschema_for::<test_call::TestCallResult>();
    let _capabilities = generator.subschema_for::<capabilities::Capabilities>();
    let _error = generator.subschema_for::<ApiError>();
    Value::Object(generator.take_definitions(true))
}

fn response_schema(name: &str) -> Value {
    if let Some(item) = name.strip_suffix("[]") {
        json!({"type": "array", "items": {"$ref": format!("#/components/schemas/{item}")}})
    } else {
        json!({"$ref": format!("#/components/schemas/{name}")})
    }
}

fn path_parameters(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter_map(|segment| {
        segment
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
    })
}

fn parameter_schema(operation: &Operation, name: &str, kind: ParameterKind) -> Value {
    match name {
        "limit" if operation.id == "history.list" => {
            json!({"type":"integer","minimum":1,"maximum":history::MAX_LIMIT,"default":history::DEFAULT_LIMIT})
        }
        "deadline_seconds" => json!({
            "type": "integer", "minimum": 1, "maximum": test_call::MAX_SECONDS,
            "default": test_call::DEFAULT_SECONDS,
        }),
        _ => match kind {
            ParameterKind::String => json!({"type": "string"}),
            ParameterKind::Integer => json!({"type": "integer", "format": "int32"}),
        },
    }
}

fn parameters(operation: &Operation) -> Vec<Value> {
    let paths = path_parameters(operation.path).map(|name| (name, true, "path"));
    let queries = operation.parameters.iter().map(|name| {
        let field = name.trim_end_matches('!');
        let location = if field == "If-Match" {
            "header"
        } else {
            "query"
        };
        (field, name.ends_with('!'), location)
    });
    paths
        .chain(queries)
        .map(|(name, required, location)| {
            let kind = operation
                .parameter_kind(name)
                .unwrap_or(ParameterKind::String);
            let schema = parameter_schema(operation, name, kind);
            json!({"name": name, "in": location, "required": required, "schema": schema})
        })
        .collect()
}

pub fn management_openapi() -> Value {
    let mut paths = Map::new();
    for operation in MANAGEMENT_OPERATIONS {
        let operation = operation.metadata();
        let mut responses = Map::new();
        responses.insert(
            operation.success_status.to_string(),
            if operation.response == "void" {
                json!({"description": "Completed"})
            } else if operation.response == "binary" {
                json!({"description":"Archived publication","headers":{"ETag":{"schema":{"type":"string"}}},"content":{"audio/wav":{"schema":{"type":"string","format":"binary"}}}})
            } else {
                json!({"description": "Observation", "content":{"application/json":{"schema": response_schema(operation.response)}}})
            },
        );
        if operation.id == "recordings.release" {
            responses.insert(
                "412".into(),
                json!({"description":"Publication has changed"}),
            );
            responses.insert(
                "428".into(),
                json!({"description":"A publication ETag is required"}),
            );
        }
        let entry = paths.entry(operation.path).or_insert_with(|| json!({}));
        entry["servers"] = json_array([json!({"url": "/"})]);
        let security = json_array([json!({"basicAuth": []})]);
        entry[operation.method.as_str()] = json!({"operationId": operation.id, "parameters": parameters(operation), "responses": responses, "security": security});
    }
    let servers = json_array([json!({"url": "/"})]);
    observation::describe(&mut paths);
    json!({"openapi": "3.2.0", "info": {"title": "Rusterisk management", "version": env!("CARGO_PKG_VERSION")}, "servers": servers, "paths": paths, "components": {"schemas": management_schemas(), "securitySchemes": {"basicAuth": {"type": "http", "scheme": "basic"}}}})
}

fn json_array<const N: usize>(values: [Value; N]) -> Value {
    Value::Array(values.into_iter().collect())
}
