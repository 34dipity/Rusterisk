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
