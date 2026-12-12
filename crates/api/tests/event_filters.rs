#[test]
fn omitted_event_filters_differ_from_explicit_empty_lists_and_invalid_nulls(
) -> Result<(), serde_json::Error> {
    let omitted: rusterisk_api::EventFilterRequest = serde_json::from_str("{}")?;
    assert_eq!(omitted, rusterisk_api::EventFilterRequest::default());
    let empty: rusterisk_api::EventFilterRequest = serde_json::from_str(r#"{"allowed":[]}"#)?;
    assert_eq!(empty.allowed, Some(Vec::new()));
    assert_eq!(empty.disallowed, None);
    for invalid in [
        r#"{"allowed":null}"#,
        r#"{"disallowed":{}}"#,
        r#"{"allowed":[{}]}"#,
        r#"{"allowed":[{"type":0}]}"#,
    ] {
        assert!(serde_json::from_str::<rusterisk_api::EventFilterRequest>(invalid).is_err());
    }
    Ok(())
}
