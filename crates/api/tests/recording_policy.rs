use rusterisk_api::RecordingIfExists;

#[test]
fn recording_conflict_policies_roundtrip_their_canonical_wire_values(
) -> Result<(), serde_json::Error> {
    for (policy, text) in [
        (RecordingIfExists::Fail, "fail"),
        (RecordingIfExists::Overwrite, "overwrite"),
        (RecordingIfExists::Append, "append"),
    ] {
        assert_eq!(serde_json::to_value(policy)?, text);
        assert_eq!(
            serde_json::from_value::<RecordingIfExists>(text.into())?,
            policy
        );
        assert_eq!(RecordingIfExists::try_from(text), Ok(policy));
    }
    assert_eq!(RecordingIfExists::default(), RecordingIfExists::Fail);
    assert_eq!(RecordingIfExists::try_from(""), Ok(RecordingIfExists::Fail));
    for (text, policy) in [
        ("FaIl", RecordingIfExists::Fail),
        ("OVERWRITE", RecordingIfExists::Overwrite),
        ("Append", RecordingIfExists::Append),
    ] {
        assert_eq!(RecordingIfExists::try_from(text), Ok(policy));
    }
    for invalid in ["replace", "fail,append", "ｆａｉｌ"] {
        assert!(RecordingIfExists::try_from(invalid).is_err());
    }
    assert!(RecordingIfExists::try_from("overwrite".repeat(4096).as_str()).is_err());
    Ok(())
}
