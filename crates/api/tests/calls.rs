use rusterisk_api::calls::CallId;

#[test]
fn call_ids_are_opaque_path_segments_and_keep_the_clients_spelling() -> Result<(), serde_json::Error>
{
    let id: CallId = serde_json::from_str(r#""desk_1-order.42""#)?;
    assert_eq!(id.as_str(), "desk_1-order.42");
    assert_eq!(serde_json::to_string(&id)?, r#""desk_1-order.42""#);
    for invalid in [
        "",
        ".",
        "..",
        "a/b",
        "a?x",
        "a#x",
        "%2e",
        "call\n",
        &"a".repeat(129),
    ] {
        assert!(CallId::try_from(invalid.to_owned()).is_err());
        assert!(serde_json::from_value::<CallId>(serde_json::json!(invalid)).is_err());
    }
    Ok(())
}

#[test]
fn routing_reports_a_committed_destination_before_ringing() -> Result<(), serde_json::Error> {
    use rusterisk_api::calls::{CallEvent, CallState};
    let event = serde_json::json!({
        "event":"updated",
        "call":{"id":"call-1","from":"gateway","caller":"101","number":"5550100",
                "state":"routing","destination":"600"}
    });
    let parsed: CallEvent = serde_json::from_value(event.clone())?;
    assert!(matches!(&parsed, CallEvent::Updated { call }
        if call.state == CallState::Routing
        && call.destination.as_deref() == Some("600")));
    assert_eq!(serde_json::to_value(parsed)?, event);
    let document = rusterisk_api::openapi();
    assert!(document["components"]["schemas"]["CallState"]["enum"]
        .as_array()
        .is_some_and(|values| values.iter().any(|value| value == "routing")));
    Ok(())
}

#[test]
fn call_conflicts_describe_the_json_error_that_explains_the_refusal() {
    let document = rusterisk_api::calls::openapi();
    for (path, method) in [
        ("/calls/{id}", "put"),
        ("/calls/{id}/destination", "put"),
        ("/calls/{id}/media", "post"),
    ] {
        let conflict = &document["paths"][path][method]["responses"]["409"];
        assert_eq!(
            conflict["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ApiError"
        );
    }
    let error = &document["components"]["schemas"]["ApiError"];
    assert_eq!(error["required"].as_array().map(Vec::len), Some(1));
    assert_eq!(error["required"][0], "message");
    assert_eq!(error["properties"]["message"]["type"], "string");
}

#[test]
fn openapi_describes_cancellation_before_dialing_and_after_pickup() {
    let document = rusterisk_api::calls::openapi();
    let call = &document["paths"]["/calls/{id}"];
    assert_eq!(
        call["delete"]["summary"],
        "Cancel a pending call or end an active call"
    );
    let ended = &call["delete"]["responses"]["204"];
    assert_eq!(
        ended["description"],
        "No pending or active call remains for this app and ID"
    );
    assert!(ended.get("content").is_none());
    assert_eq!(
        call["put"]["responses"]["409"]["description"],
        "The ID conflicts with an earlier request or a hangup cancelled the call"
    );
}

#[test]
fn the_public_openapi_contract_matches_the_phone_server() {
    let document = rusterisk_api::openapi();
    assert!(document["paths"].get("/events").is_some());
    assert!(document["paths"].get("/channels").is_none());
    assert!(document["components"]["schemas"]
        .get("AsteriskInfo")
        .is_none());
    assert_eq!(document, rusterisk_api::calls::openapi());
}

#[test]
fn recording_completion_reports_storage_separately_from_acceptance() -> Result<(), serde_json::Error>
{
    use rusterisk_api::calls::CallEvent;
    for stored in [true, false] {
        let event = CallEvent::RecordingFinished {
            id: serde_json::from_str(r#""order-1""#)?,
            name: serde_json::from_str(r#""note""#)?,
            stored,
        };
        let body = serde_json::json!({"event":"recording_finished","id":"order-1","name":"note","stored":stored});
        assert_eq!(serde_json::to_value(&event)?, body);
        assert_eq!(serde_json::from_value::<CallEvent>(body)?, event);
    }
    Ok(())
}

#[test]
fn the_media_operation_describes_acceptance_separately_from_completion() {
    let document = rusterisk_api::calls::openapi();
    let operation = &document["paths"]["/calls/{id}/media"]["post"];
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/MediaRequest"
    );
    assert!(operation["responses"]["202"].is_object());
    assert!(operation["responses"]["202"].get("content").is_none());
    for status in ["403", "404", "409", "501"] {
        assert!(operation["responses"][status].is_object());
    }
}

#[test]
fn media_requests_select_a_side_or_a_recording_without_accepting_paths(
) -> Result<(), serde_json::Error> {
    use rusterisk_api::calls::MediaRequest;
    for text in [
        r#"{"operation":"send_digits","side":"destination","digits":"1*2#"}"#,
        r#"{"operation":"play","side":"source","sound":"en/welcome"}"#,
        r#"{"operation":"hold","side":"source","sound":"hold"}"#,
        r#"{"operation":"hold","side":"destination"}"#,
        r#"{"operation":"resume","side":"source"}"#,
        r#"{"operation":"record","name":"visit-1"}"#,
        r#"{"operation":"stop_recording","name":"visit-1"}"#,
    ] {
        let request: MediaRequest = serde_json::from_str(text)?;
        assert_eq!(serde_json::to_string(&request)?, text);
    }
    for bad in [
        r#"{"operation":"record","name":"../other"}"#,
        r#"{"operation":"record","name":"a","overwrite":true}"#,
        r#"{"operation":"play","side":"source","sound":"/tmp/other"}"#,
        r#"{"operation":"hold","side":"source","sound":"../other"}"#,
        r#"{"operation":"resume","side":"source","sound":"hold"}"#,
        r#"{"operation":"send_digits","side":"other","digits":"1"}"#,
    ] {
        assert!(serde_json::from_str::<MediaRequest>(bad).is_err());
    }
    Ok(())
}

#[test]
fn keypad_events_name_the_call_and_the_sender() -> Result<(), serde_json::Error> {
    use rusterisk_api::calls::{CallEvent, CallSide};
    let text =
        r##"{"event":"digit","id":"order-1","side":"source","digit":"#","duration_ms":100}"##;
    let event = CallEvent::Digit {
        id: serde_json::from_str(r#""order-1""#)?,
        side: CallSide::Source,
        digit: '#',
        duration_ms: 100,
    };
    assert_eq!(event, serde_json::from_str(text)?);
    assert_eq!(serde_json::to_string(&event)?, text);
    assert_eq!(
        serde_json::to_string(&CallSide::Destination)?,
        r#""destination""#
    );
    Ok(())
}

#[test]
fn openapi_describes_authenticated_call_operations_and_ndjson_items() {
    use rusterisk_api::calls::openapi;
    let doc = openapi();
    assert_eq!(doc["openapi"], "3.2.0");
    assert_eq!(doc["security"][0], serde_json::json!({"app": []}));
    assert_eq!(
        doc["components"]["securitySchemes"]["app"],
        serde_json::json!({"type":"http","scheme":"basic"})
    );
    let paths = &doc["paths"];
    let mut names = std::collections::BTreeSet::new();
    for operation in rusterisk_api::calls::CallOperation::ALL {
        let method = operation.method().upper().to_ascii_lowercase();
        assert_eq!(
            paths[operation.path()][method]["operationId"],
            operation.id()
        );
        assert!(names.insert(operation.id()));
    }
    let items = &paths["/events"]["get"]["responses"]["200"]["content"]["application/x-ndjson"];
    assert_eq!(
        items["itemSchema"]["$ref"],
        "#/components/schemas/CallEvent"
    );
    assert!(items.get("schema").is_none());
    assert!(paths.get("/ari").is_none());
    let call = &paths["/calls/{id}"];
    for method in ["get", "put", "delete"] {
        let id = &call[method]["parameters"][0];
        assert_eq!(id["name"], "id");
        assert_eq!(id["in"], "path");
        assert_eq!(id["required"], true);
        assert_eq!(id["schema"]["$ref"], "#/components/schemas/CallId");
        assert!(call[method]["responses"]["401"].is_object());
    }
    assert!(call["delete"]["responses"]["204"].get("content").is_none());
    assert_eq!(
        call["get"]["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/CallSnapshot"
    );
    for (path, model) in [
        ("/calls/{id}", "CallRequest"),
        ("/calls/{id}/destination", "ChooseDestination"),
    ] {
        let operation = &paths[path]["put"];
        let body = &operation["requestBody"];
        assert_eq!(body["required"], true);
        assert_eq!(
            body["content"]["application/json"]["schema"]["$ref"],
            format!("#/components/schemas/{model}")
        );
        assert!(operation["responses"]["409"].is_object());
        assert_eq!(
            doc["components"]["schemas"][model]["additionalProperties"],
            false
        );
    }
    let schemas = &doc["components"]["schemas"];
    assert_eq!(schemas["CallId"]["maxLength"], 128);
    assert!(schemas["CallEvent"]["oneOf"].is_array());
    assert!(!doc.to_string().contains("#/$defs/"));
}

#[test]
fn commands_only_accept_a_source_number_or_a_local_destination() -> Result<(), serde_json::Error> {
    use rusterisk_api::calls::{CallRequest, ChooseDestination};
    let request: CallRequest = serde_json::from_str(r#"{"from":"101","number":"901"}"#)?;
    assert_eq!(request.from, "101");
    assert_eq!(request.number, "901");
    let choose: ChooseDestination = serde_json::from_str(r#"{"destination":"102"}"#)?;
    assert_eq!(choose.destination, "102");
    for text in [
        r#"{"from":"101","number":"901","trunk":"gateway"}"#,
        r#"{"from":"101","number":"901","caller":"102"}"#,
        r#"{"number":"101"}"#,
    ] {
        assert!(serde_json::from_str::<CallRequest>(text).is_err());
    }
    assert!(
        serde_json::from_str::<ChooseDestination>(r#"{"destination":"102","from":"101"}"#).is_err()
    );
    Ok(())
}

#[test]
fn snapshots_and_live_events_share_one_call_identity() -> Result<(), serde_json::Error> {
    use rusterisk_api::calls::{CallEvent, CallSnapshot, CallState};
    let mut call: CallSnapshot = serde_json::from_str(
        r#"{"id":"call-1","from":"gateway","caller":"101","number":"5550100","state":"awaiting_destination"}"#,
    )?;
    assert_eq!(call.state, CallState::AwaitingDestination);
    assert_eq!(call.destination, None);
    let live = CallEvent::Incoming { call: call.clone() };
    let snapshot = CallEvent::Snapshot {
        calls: Vec::from([call.clone()]),
    };
    let first = serde_json::to_value(snapshot)?;
    assert_eq!(first["event"], "snapshot");
    assert_eq!(first["calls"][0], serde_json::to_value(&live)?["call"]);
    assert_eq!(serde_json::to_value(live)?["event"], "incoming");
    for state in [
        CallState::Calling,
        CallState::Routing,
        CallState::Ringing,
        CallState::Answered,
        CallState::Connected,
        CallState::Ended,
        CallState::Interrupted,
    ] {
        call.state = state;
        let value = serde_json::to_value(CallEvent::Updated { call: call.clone() })?;
        assert_eq!(value["event"], "updated");
        assert_eq!(value["call"]["id"], "call-1");
        assert_eq!(
            serde_json::from_value::<CallSnapshot>(value["call"].clone())?,
            call
        );
    }
    Ok(())
}
