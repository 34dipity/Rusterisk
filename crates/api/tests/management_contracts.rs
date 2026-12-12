use rusterisk_api::{
    management_openapi, resources_for, swagger_for, DiscoveryFormat, ManagementOperation, Method,
    MANAGEMENT_OPERATIONS, OPERATIONS,
};

#[test]
fn history_and_conditional_archiving_have_authenticated_management_routes() {
    let document = management_openapi();
    let history = &document["paths"]["/rusterisk/call-history"]["get"];
    assert_eq!(history["operationId"], "history.list");
    let metadata = ManagementOperation::CallHistory.metadata();
    assert_eq!(
        metadata.parameter_kind("limit"),
        Some(rusterisk_api::ParameterKind::Integer)
    );
    assert_eq!(
        metadata.parameter_kind("cursor"),
        Some(rusterisk_api::ParameterKind::String)
    );
    let archive = &document["paths"]["/rusterisk/recordings/{recordingName}/archive"];
    assert!(archive["get"]["responses"]["200"]["headers"]["ETag"].is_object());
    let deletion = &archive["delete"];
    assert!(deletion["security"][0]["basicAuth"].is_array());
    assert!(deletion["responses"]["412"].is_object());
    assert!(deletion["responses"]["428"].is_object());
}

#[test]
fn configuration_reload_has_a_separate_closed_management_contract() {
    assert_eq!(
        MANAGEMENT_OPERATIONS,
        &[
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
        ]
    );
    let operation = ManagementOperation::ReloadConfiguration;
    let metadata = operation.metadata();
    assert_eq!(metadata.id, "configuration.reload");
    assert_eq!(metadata.method, Method::Post);
    assert_eq!(metadata.path, "/rusterisk/configuration/reload");
    assert_eq!(metadata.response, "void");
    assert_eq!(metadata.success_status, 204);
    assert!(metadata.parameters.is_empty());
    assert!(metadata.matches("POST", "/rusterisk/configuration/reload"));
    assert!(!metadata.matches("GET", "/rusterisk/configuration/reload"));
    assert!(!metadata.matches("POST", "/ari/rusterisk/configuration/reload"));
    assert!(OPERATIONS
        .iter()
        .all(|entry| entry.id != metadata.id && entry.path != metadata.path));
    assert!(!rusterisk_api::is_known_operation("POST", metadata.path));
}

#[test]
fn test_call_contract_carries_the_nominated_endpoint_and_deadline() {
    let operation = ManagementOperation::TestCall.metadata();
    assert_eq!(operation.path, rusterisk_api::test_call::PATH);
    let entry = &management_openapi()["paths"][operation.path];
    assert_eq!(entry["servers"][0]["url"], "/");
    let method = &entry["post"];
    assert_eq!(method["operationId"], "testCalls.probe");
    let parameters = &method["parameters"];
    assert_eq!(parameters[0]["name"], "number");
    assert_eq!(parameters[1]["in"], "query");
    assert_eq!(parameters[1]["name"], "deadline_seconds");
    let schema = &parameters[1]["schema"];
    assert_eq!(schema["type"], "integer");
    assert_eq!(schema["minimum"], 1);
    assert_eq!(schema["maximum"], rusterisk_api::test_call::MAX_SECONDS);
    assert_eq!(schema["default"], rusterisk_api::test_call::DEFAULT_SECONDS);
    assert_eq!(
        method["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/TestCallResult"
    );
}

#[test]
fn management_openapi_describes_only_the_native_management_routes() {
    let document = management_openapi();
    let metadata = ManagementOperation::ReloadConfiguration.metadata();
    assert_eq!(document["openapi"], "3.2.0");
    assert_eq!(document["servers"][0]["url"], "/");
    assert_eq!(document["servers"].as_array().map(Vec::len), Some(1));
    let path = &document["paths"][metadata.path];
    assert_eq!(path["servers"][0]["url"], "/");
    assert_eq!(path["servers"].as_array().map(Vec::len), Some(1));
    let operation = &path[metadata.method.as_str()];
    assert_eq!(operation["operationId"], metadata.id);
    assert!(operation["responses"].get("204").is_some());
    for status in ["200", "201", "202"] {
        assert!(operation["responses"].get(status).is_none());
    }
    assert!(operation["responses"]["204"].get("content").is_none());
    assert!(operation.get("requestBody").is_none());
    assert!(operation["parameters"]
        .as_array()
        .is_some_and(Vec::is_empty));
    assert!(operation["security"].as_array().is_some_and(|security| {
        security.iter().any(|requirement| {
            requirement["basicAuth"]
                .as_array()
                .is_some_and(Vec::is_empty)
        })
    }));
    let paths = &document["paths"];
    assert!(paths
        .as_object()
        .is_some_and(|routes| routes.keys().all(|path| path.starts_with("/rusterisk/"))));
    let schemas = &document["components"]["schemas"];
    for name in [
        "Application",
        "AsteriskInfo",
        "Event",
        "Channel",
        "CallEvent",
    ] {
        assert!(schemas.get(name).is_none(), "{name}");
    }
    for operation in MANAGEMENT_OPERATIONS {
        let operation = operation.metadata();
        assert_eq!(
            document["paths"][operation.path][operation.method.as_str()]["operationId"],
            operation.id
        );
    }
}

#[test]
fn capabilities_publish_verified_paths_separately_from_operation_coverage() {
    let document = management_openapi();
    let operation = &document["paths"]["/rusterisk/capabilities"]["get"];
    assert_eq!(operation["operationId"], "capabilities.get");
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/Capabilities"
    );
    let properties = &schemas["Capabilities"]["properties"];
    assert!(properties["operations"]["items"]["$ref"].is_string());
    assert!(properties["verified_call_paths"]["items"]["$ref"].is_string());
}

#[test]
fn both_swagger_formats_keep_management_outside_ari_discovery(
) -> Result<(), rusterisk_api::SwaggerError> {
    let metadata = ManagementOperation::ReloadConfiguration.metadata();
    for format in [DiscoveryFormat::Asterisk, DiscoveryFormat::Standard] {
        let resources = resources_for(format);
        let declarations = resources["apis"]
            .as_array()
            .ok_or(rusterisk_api::SwaggerError::Capacity)?;
        assert!(declarations.iter().all(|entry| {
            entry["path"] != "/api-docs/configuration.{format}"
                && entry["path"] != "/api-docs/rusterisk.{format}"
        }));
        let names: std::collections::BTreeSet<_> = OPERATIONS
            .iter()
            .map(rusterisk_api::Operation::resource)
            .collect();
        for resource in names.into_iter().chain(["configuration", "rusterisk"]) {
            let document = swagger_for(resource, format)?;
            assert_eq!(document["basePath"], "/ari");
            let paths = document["apis"]
                .as_array()
                .ok_or(rusterisk_api::SwaggerError::Capacity)?;
            assert!(paths.iter().all(|entry| entry["path"] != metadata.path));
        }
    }
    Ok(())
}

#[test]
fn runtime_diagnosis_requires_authentication_and_defines_all_counters() {
    let document = management_openapi();
    let operation = ManagementOperation::DiagnoseRuntime.metadata();
    let get = &document["paths"][operation.path]["get"];
    assert!(get["security"][0]["basicAuth"].is_array());
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["RuntimeActivity"]["properties"]["call_slots"]["$ref"],
        "#/components/schemas/CallSlots"
    );
    for counter in ["active", "awaiting_release", "limit", "capacity_refusals"] {
        assert_eq!(
            schemas["CallSlots"]["properties"][counter]["type"],
            "integer"
        );
    }
    for name in ["control", "signaling", "media"] {
        assert_eq!(
            schemas["RuntimeActivity"]["properties"][name]["$ref"],
            "#/components/schemas/LoopActivity"
        );
    }
    for name in ["turns", "late_turns", "drops"] {
        assert_eq!(
            schemas["LoopActivity"]["properties"][name]["type"],
            "integer"
        );
    }
}
#[test]
fn endpoint_reports_distinguish_fixed_destinations_and_current_registrations() {
    let document = management_openapi();
    for path in [
        "/rusterisk/diagnostics/channels",
        "/rusterisk/diagnostics/endpoints",
        "/rusterisk/diagnostics/endpoints/{resource}",
    ] {
        assert!(document["paths"][path]["get"]["security"][0]["basicAuth"].is_array());
    }
    let fields = &document["components"]["schemas"]["EndpointDiagnosis"]["properties"];
    for key in [
        "resource",
        "available",
        "registration",
        "static_contact",
        "channel_ids",
    ] {
        assert!(fields.get(key).is_some(), "{key}");
    }
    assert!(fields.get("technology").is_none());
}

#[test]
fn call_legs_include_the_current_media_bridge_when_connected() {
    let document = management_openapi();
    let fields = &document["components"]["schemas"]["ChannelDiagnosis"]["properties"];
    assert!(fields.get("bridge_id").is_some());
}

#[test]
fn route_diagnosis_identifies_the_source_and_dialed_number() {
    let operation = ManagementOperation::DiagnoseExtension.metadata();
    assert_eq!(
        operation.path,
        "/rusterisk/diagnostics/extensions/{from}/{number}"
    );
    let document = management_openapi();
    let fields = &document["components"]["schemas"]["RouteDiagnosis"]["properties"];
    assert!(fields.get("from").is_some());
    assert!(fields.get("number").is_some());
    assert!(fields.get("steps").is_none());
    assert!(document["components"]["schemas"].get("RouteStep").is_none());
}

#[test]
fn echo_tests_target_an_extension_number() {
    assert_eq!(
        ManagementOperation::TestCall.metadata().path,
        "/rusterisk/test-calls/{number}"
    );
}

#[test]
fn endpoint_watches_use_one_name_and_the_current_diagnostic_types() {
    assert_eq!(
        rusterisk_api::observation::ENDPOINT_PATH,
        "/rusterisk/observe/endpoints/{resource}"
    );
    let document = management_openapi();
    let schemas = &document["components"]["schemas"];
    for path in [
        rusterisk_api::observation::CHANNEL_PATH,
        rusterisk_api::observation::ENDPOINT_PATH,
    ] {
        let stream = &document["paths"][path]["get"]["responses"]["200"]["content"]
            [rusterisk_api::observation::CONTENT_TYPE];
        assert_eq!(
            stream["itemSchema"]["$ref"],
            "#/components/schemas/WatchRecord"
        );
        assert!(stream.get("x-ndjson-item").is_none());
    }
    let watch = schemas["WatchRecord"].to_string();
    for name in ["ChannelDiagnosis", "EndpointDiagnosis", "WatchChange"] {
        assert!(watch.contains(name), "{watch}");
    }
}
