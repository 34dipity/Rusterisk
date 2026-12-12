use rusterisk_api::AsteriskInfo;

#[test]
fn system_information_preserves_every_optional_section_and_configuration_limit(
) -> Result<(), serde_json::Error> {
    let sections = serde_json::json!({
        "build": {"os":"Linux", "kernel":"6.12", "options":"", "machine":"aarch64", "date":"2026-11-16", "user":"builder"},
        "system": {"version":"22.9.0", "entity_id":"00:11:22:33:44:55"},
        "config": {"name":"reference", "default_language":"en", "max_channels":64, "max_open_files":4096, "max_load":1.25, "setid":{"user":"65532", "group":"65532"}},
        "status": {"startup_time":"2026-11-15T17:00:00Z", "last_reload_time":"2026-11-15T17:01:00Z"}
    });
    for mask in 0..16 {
        let mut value = serde_json::json!({});
        for (index, name) in ["build", "system", "config", "status"]
            .into_iter()
            .enumerate()
        {
            if mask & (1 << index) != 0 {
                value[name] = sections[name].clone();
            }
        }
        let info: AsteriskInfo = serde_json::from_value(value.clone())?;
        assert_eq!(serde_json::to_value(info)?, value);
    }
    let minimal = serde_json::json!({"config":{"name":"reference", "default_language":"en", "setid":{"user":"", "group":""}}});
    let info: AsteriskInfo = serde_json::from_value(minimal.clone())?;
    assert_eq!(serde_json::to_value(info)?, minimal);
    Ok(())
}
