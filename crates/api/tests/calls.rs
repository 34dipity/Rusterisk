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
