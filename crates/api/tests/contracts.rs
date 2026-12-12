use rusterisk_api::{openapi, ChannelId, MANAGEMENT_OPERATIONS};

#[test]
fn identifiers_are_bounded_path_segments() {
    for value in ["", "../secret", "a/b", "a?b", "a b"] {
        assert!(ChannelId::try_from(value.to_owned()).is_err());
    }
    assert!(ChannelId::try_from("a".repeat(129)).is_err());
    assert!(ChannelId::try_from("custom-channel_123.45".to_owned()).is_ok());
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
