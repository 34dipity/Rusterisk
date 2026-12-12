use rusterisk_api::{openapi, ChannelId, Event, EventKind, MANAGEMENT_OPERATIONS};

#[test]
fn dialplan_events_preserve_the_application_and_expanded_arguments() -> Result<(), serde_json::Error>
{
    let channel = serde_json::json!({
        "id":"incoming", "name":"PJSIP/phone", "state":"Up", "accountcode":"",
        "caller":{"name":"","number":""}, "connected":{"name":"","number":""},
        "dialplan":{"context":"office","exten":"123","priority":1,"app_name":"Stasis","app_data":"calls,123"},
        "creationtime":"now", "language":"en"
    });
    let value = serde_json::json!({
        "type":"ChannelDialplan", "application":"calls", "timestamp":"now",
        "channel":channel, "dialplan_app":"Stasis", "dialplan_app_data":"calls,123"
    });
    let event: Event = serde_json::from_value(value.clone())?;
    assert_eq!(event.kind.event_type(), "ChannelDialplan");
    assert_eq!(serde_json::to_value(event)?, value);
    Ok(())
}

#[test]
fn channel_snapshots_preserve_optional_transport_variables() -> Result<(), serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(
        r#"{"id":"external","name":"UnicastRTP/peer","state":"Up","accountcode":"","caller":{"name":"","number":""},"connected":{"name":"","number":""},"dialplan":{"context":"default","exten":"s","priority":1,"app_name":"Stasis","app_data":"calls"},"creationtime":"now","language":"en","channelvars":{"UNICASTRTP_LOCAL_ADDRESS":"127.0.0.1","UNICASTRTP_LOCAL_PORT":"10000"}}"#,
    )?;
    let channel: rusterisk_api::Channel = serde_json::from_value(value.clone())?;
    assert_eq!(serde_json::to_value(channel)?, value);
    let mut omitted = value;
    assert!(omitted
        .as_object_mut()
        .is_some_and(|object| object.remove("channelvars").is_some()));
    let channel: rusterisk_api::Channel = serde_json::from_value(omitted.clone())?;
    assert_eq!(serde_json::to_value(channel)?, omitted);
    Ok(())
}

#[test]
fn endpoint_state_events_preserve_the_complete_resource_snapshot() -> Result<(), serde_json::Error>
{
    let value = serde_json::json!({"type":"EndpointStateChange", "application":"calls", "timestamp":"now", "endpoint":{"technology":"PJSIP", "resource":"phone", "state":"online", "channel_ids":[]}});
    let event: Event = serde_json::from_value(value.clone())?;
    assert_eq!(event.kind.event_type(), "EndpointStateChange");
    assert_eq!(serde_json::to_value(event)?, value);
    Ok(())
}

#[test]
fn app_snapshots_preserve_required_event_filters() -> Result<(), serde_json::Error> {
    let value = serde_json::from_str::<serde_json::Value>(
        r#"{"name":"calls","channel_ids":[],"bridge_ids":[],"endpoint_ids":[],"device_names":[],"events_allowed":[{"type":"StasisStart"}],"events_disallowed":[{"type":"ChannelVarset"}]}"#,
    )?;
    let app: rusterisk_api::Application = serde_json::from_value(value.clone())?;
    assert_eq!(serde_json::to_value(app)?, value);
    let mut incomplete = value;
    assert!(incomplete
        .as_object_mut()
        .is_some_and(|object| object.remove("events_allowed").is_some()));
    assert!(serde_json::from_value::<rusterisk_api::Application>(incomplete).is_err());
    Ok(())
}

#[test]
fn bridge_video_fields_are_optional_and_keep_the_reference_modes() -> Result<(), serde_json::Error>
{
    let minimal = serde_json::json!({"id":"bridge", "technology":"simple_bridge", "bridge_type":"mixing", "bridge_class":"stasis", "creator":"Stasis", "name":"Conversation", "channels":[], "creationtime":"now"});
    let bridge: rusterisk_api::Bridge = serde_json::from_value(minimal.clone())?;
    assert_eq!(serde_json::to_value(bridge)?, minimal);
    for mode in ["none", "talker", "sfu", "single"] {
        let mut value = minimal.clone();
        value["video_mode"] = mode.into();
        value["video_source_id"] = "phone".into();
        let bridge: rusterisk_api::Bridge = serde_json::from_value(value.clone())?;
        assert_eq!(serde_json::to_value(bridge)?, value);
    }
    let mut invalid = minimal;
    invalid["video_mode"] = "active".into();
    assert!(serde_json::from_value::<rusterisk_api::Bridge>(invalid).is_err());
    Ok(())
}

#[test]
fn endpoint_availability_is_optional_and_accepts_only_reference_states(
) -> Result<(), serde_json::Error> {
    let minimal = serde_json::json!({"technology":"PJSIP", "resource":"phone", "channel_ids":[]});
    let endpoint: rusterisk_api::Endpoint = serde_json::from_value(minimal.clone())?;
    assert_eq!(serde_json::to_value(endpoint)?, minimal);
    for state in ["unknown", "offline", "online"] {
        let mut value = minimal.clone();
        value["state"] = state.into();
        let endpoint: rusterisk_api::Endpoint = serde_json::from_value(value.clone())?;
        assert_eq!(serde_json::to_value(endpoint)?, value);
    }
    let mut invalid = minimal;
    invalid["state"] = "connected".into();
    assert!(serde_json::from_value::<rusterisk_api::Endpoint>(invalid).is_err());
    Ok(())
}

#[test]
fn identifiers_are_bounded_path_segments() {
    for value in ["", "../secret", "a/b", "a?b", "a b"] {
        assert!(ChannelId::try_from(value.to_owned()).is_err());
    }
    assert!(ChannelId::try_from("a".repeat(129)).is_err());
    assert!(ChannelId::try_from("custom-channel_123.45".to_owned()).is_ok());
}

#[test]
fn recording_metadata_can_be_absent_and_available_fields_roundtrip() -> Result<(), serde_json::Error>
{
    let minimal = serde_json::json!({"name":"call", "format":"wav", "state":"queued", "target_uri":"channel:phone"});
    let recording: rusterisk_api::LiveRecording = serde_json::from_value(minimal.clone())?;
    assert_eq!(serde_json::to_value(recording)?, minimal);
    let detailed = serde_json::json!({"name":"call", "format":"wav", "state":"failed", "target_uri":"channel:phone",
        "duration":5, "talking_duration":3, "silence_duration":2, "cause":"write failed"});
    let recording: rusterisk_api::LiveRecording = serde_json::from_value(detailed.clone())?;
    assert_eq!(serde_json::to_value(recording)?, detailed);
    Ok(())
}

#[test]
fn continuing_playback_preserves_its_current_and_next_media() -> Result<(), serde_json::Error> {
    let value = serde_json::json!({"type":"PlaybackContinuing", "application":"calls", "timestamp":"now",
        "playback":{"id":"play", "media_uri":"sound:first", "next_media_uri":"sound:second", "target_uri":"channel:phone", "language":"en", "state":"continuing"}});
    let event: Event = serde_json::from_value(value.clone())?;
    assert_eq!(serde_json::to_value(event)?, value);
    Ok(())
}

#[test]
fn declared_operations_match_complete_paths_and_their_exact_method() {
    for operation in MANAGEMENT_OPERATIONS {
        let operation = operation.metadata();
        let path = operation
            .path
            .split('/')
            .map(|part| if part.starts_with('{') { "item" } else { part })
            .collect::<Vec<_>>()
            .join("/");
        assert!(
            operation.matches(operation.method.upper(), &path),
            "{}",
            operation.id
        );
        assert!(!operation.matches("PATCH", &path), "{}", operation.id);
        assert!(
            !operation.matches(operation.method.upper(), &format!("{path}/extra")),
            "{}",
            operation.id
        );
        assert!(
            !operation.matches(operation.method.upper(), &format!("/extra{path}")),
            "{}",
            operation.id
        );
    }
}

#[test]
fn event_wire_shape_preserves_asterisk_discriminator() -> Result<(), serde_json::Error> {
    let event: Event = serde_json::from_str(
        r#"{"type":"StasisStart","timestamp":"2026-11-15T00:00:00.000+0900","application":"test","args":[],"channel":{"id":"phone","name":"PJSIP/phone-1","state":"Up","accountcode":"","caller":{"name":"","number":"100"},"connected":{"name":"","number":""},"dialplan":{"context":"internal","exten":"100","priority":1,"app_name":"Stasis","app_data":"test"},"creationtime":"2026-11-15T00:00:00.000+0900","language":"en"}}"#,
    )?;
    assert!(matches!(event.kind, EventKind::StasisStart { .. }));
    let mut json = serde_json::to_value(event)?;
    assert_eq!(json["type"], "StasisStart");
    assert_eq!(json["channel"]["state"], "Up");
    assert!(json.get("kind").is_none());
    json["type"] = "ApplicationMoveFailed".into();
    json["destination"] = "missing".into();
    json["args"] = serde_json::to_value(["retry"])?;
    let failed: Event = serde_json::from_value(json.clone())?;
    assert!(
        matches!(&failed.kind, EventKind::ApplicationMoveFailed { destination, args, .. } if destination == "missing" && args == &["retry"])
    );
    assert_eq!(serde_json::to_value(failed)?, json);
    Ok(())
}

#[test]
fn openapi_references_resolve_and_body_parameters_use_request_body() {
    fn verify(value: &serde_json::Value, root: &serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                if let Some(reference) = fields.get("$ref").and_then(serde_json::Value::as_str) {
                    assert!(
                        reference
                            .strip_prefix('#')
                            .is_some_and(|pointer| root.pointer(pointer).is_some()),
                        "unresolved reference {reference}"
                    );
                }
                assert_ne!(
                    fields.get("in").and_then(serde_json::Value::as_str),
                    Some("body")
                );
                for item in fields.values() {
                    verify(item, root);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    verify(item, root);
                }
            }
            serde_json::Value::Null
            | serde_json::Value::Bool(_)
            | serde_json::Value::Number(_)
            | serde_json::Value::String(_) => {}
        }
    }
    for document in [openapi(), rusterisk_api::management_openapi()] {
        verify(&document, &document);
    }
}
