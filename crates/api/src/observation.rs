use crate::diagnosis::{ChannelDiagnosis, EndpointDiagnosis};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const CHANNEL_PATH: &str = "/rusterisk/observe/channels/{channelId}";
pub const ENDPOINT_PATH: &str = "/rusterisk/observe/endpoints/{resource}";
pub const CONTENT_TYPE: &str = "application/x-ndjson";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WatchChange {
    Started,
    Changed,
    Ended,
    Contact,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchRecord {
    pub timestamp: String,
    #[serde(flatten)]
    pub entry: WatchEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WatchEntry {
    Snapshot {
        channels: Vec<ChannelDiagnosis>,
        endpoint: Option<EndpointDiagnosis>,
    },
    Event {
        event: WatchChange,
        channel: Option<ChannelDiagnosis>,
        endpoint: Option<EndpointDiagnosis>,
    },
    Gap {
        reason: String,
        skipped: Option<u64>,
    },
}

pub(super) fn describe(paths: &mut serde_json::Map<String, serde_json::Value>) {
    use serde_json::json;
    for (path, id) in [
        (CHANNEL_PATH, "observe.channel"),
        (ENDPOINT_PATH, "observe.endpoint"),
    ] {
        let parameters: Vec<_> = super::path_parameters(path)
            .map(|name| json!({"name":name,"in":"path","required":true,"schema":{"type":"string"}}))
            .collect();
        paths.insert(path.into(), json!({
            "servers": super::json_array([json!({"url": "/"})]),
            "get": {
                "operationId": id,
                "parameters": parameters,
                "security": super::json_array([json!({"basicAuth": super::json_array([])})]),
                "responses": {"200": {
                    "description": "Stream of timestamped call observations",
                    "content": {(CONTENT_TYPE): {"itemSchema": {"$ref": "#/components/schemas/WatchRecord"}}}
                }}
            }
        }));
    }
}
