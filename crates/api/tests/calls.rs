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
