use super::{CallEvent, CallId, CallRequest, CallSnapshot, ChooseDestination};
use crate::{json_array, Method};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOperation {
    Events,
    Originate,
    Get,
    End,
    Choose,
    Media,
}

impl CallOperation {
    pub const ALL: [Self; 6] = [
        Self::Events,
        Self::Originate,
        Self::Get,
        Self::End,
        Self::Choose,
        Self::Media,
    ];

    pub const fn path(self) -> &'static str {
        match self {
            Self::Events => "/events",
            Self::Originate | Self::Get | Self::End => "/calls/{id}",
            Self::Choose => "/calls/{id}/destination",
            Self::Media => "/calls/{id}/media",
        }
    }

    pub const fn method(self) -> Method {
        match self {
            Self::Events | Self::Get => Method::Get,
            Self::Originate | Self::Choose => Method::Put,
            Self::End => Method::Delete,
            Self::Media => Method::Post,
        }
    }

    const fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Events => (
                "callEvents",
                "Read the current calls and subsequent changes",
            ),
            Self::Originate => (
                "originateCall",
                "Ring the source phone once for the supplied call ID",
            ),
            Self::Get => ("getCall", "Read a live call"),
            Self::End => ("endCall", "Cancel a pending call or end an active call"),
            Self::Media => (
                "callMedia",
                "Send digits, play a sound, or control recording on an answered call",
            ),
            Self::Choose => (
                "chooseDestination",
                "Choose a local destination before the fallback deadline",
            ),
        }
    }

    pub const fn id(self) -> &'static str {
        self.description().0
    }

    fn describe(self, generator: &mut schemars::SchemaGenerator) -> Value {
        let (name, summary) = self.description();
        let mut operation = json!({
            "operationId": name, "summary": summary,
            "responses": {
                "401": {"description":"App credentials required"},
                "403": {"description":"Operation outside the app permissions"},
                "503": {"description":"Call control unavailable"}
            }
        });
        if self != Self::Events {
            operation["parameters"] = json_array([json!({
                "name":"id", "in":"path", "required":true, "schema":generator.subschema_for::<CallId>()
            })]);
            operation["responses"]["400"] = json!({"description":"Invalid identifier or request"});
        }
        if matches!(self, Self::Get | Self::Choose | Self::Media) {
            operation["responses"]["404"] = json!({"description":"No matching live call"});
        }
        let body = match self {
            Self::Originate => Some((
                generator.subschema_for::<CallRequest>(),
                "The ID conflicts with an earlier request or a hangup cancelled the call",
            )),
            Self::Media => Some((
                generator.subschema_for::<super::MediaRequest>(),
                "Call or recording unavailable",
            )),
            Self::Choose => Some((
                generator.subschema_for::<ChooseDestination>(),
                "Call ID or destination already used",
            )),
            Self::End | Self::Events | Self::Get => None,
        };
        if let Some((schema, conflict)) = body {
            operation["requestBody"] =
                json!({"required":true, "content":{"application/json":{"schema":schema}}});
            operation["responses"]["409"] = json!({
                "description": conflict,
                "content":{"application/json":{"schema": generator.subschema_for::<crate::ApiError>()}}
            });
            operation["responses"]["413"] = json!({"description":"Request too large"});
            operation["responses"]["415"] = json!({"description":"Expected JSON"});
            operation["responses"]["422"] = json!({"description":"Invalid request fields"});
        }
        match self {
            Self::Events => {
                operation["responses"]["200"] = json!({
                    "description":"One snapshot followed by newline-delimited events",
                    "content":{"application/x-ndjson":{"itemSchema": generator.subschema_for::<CallEvent>()}}
                })
            }
            Self::Media => {
                operation["responses"]["202"] = json!({"description":"Media request accepted"});
                operation["responses"]["501"] =
                    json!({"description":"Media operation unsupported by this phone"});
            }
            Self::End => {
                operation["responses"]["204"] =
                    json!({"description":"No pending or active call remains for this app and ID"})
            }
            Self::Get | Self::Originate | Self::Choose => {
                operation["responses"]["200"] = json!({
                    "description":"Call state",
                    "content":{"application/json":{"schema":generator.subschema_for::<CallSnapshot>()}}
                })
            }
        }
        operation
    }
}

pub fn openapi() -> Value {
    let mut settings = schemars::generate::SchemaSettings::draft2020_12();
    settings.definitions_path = "/components/schemas".into();
    let mut generator = settings.into_generator();
    let mut paths = json!({});
    for operation in CallOperation::ALL {
        paths[operation.path()][operation.method().as_str()] = operation.describe(&mut generator);
    }
    json!({
        "openapi": "3.2.0",
        "info": {"title":"Rusterisk call API","version":env!("CARGO_PKG_VERSION")},
        "security": json_array([json!({"app": []})]),
        "paths": paths,
        "components": {
            "securitySchemes":{"app":{"type":"http","scheme":"basic"}},
            "schemas":generator.take_definitions(true)
        }
    })
}
