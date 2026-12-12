use rusterisk_api::{Event, EventKind};

#[test]
fn hangup_requests_preserve_omitted_flags_and_optional_technology_causes(
) -> Result<(), serde_json::Error> {
    let channel: serde_json::Value = serde_json::from_str(
        r#"{"id":"external","name":"WebSocket/INCOMING/peer","state":"Up","accountcode":"","caller":{"name":"","number":""},"connected":{"name":"","number":""},"dialplan":{"context":"default","exten":"s","priority":1,"app_name":"Stasis","app_data":"calls"},"creationtime":"now","language":"en"}"#,
    )?;
    for (cause, soft, technology) in [
        (Some(16), None, None),
        (None, Some(false), None),
        (None, None, None),
        (Some(21), Some(true), Some(-42)),
    ] {
        let mut value = serde_json::json!({"type":"ChannelHangupRequest", "application":"calls", "timestamp":"now", "channel":channel});
        if let Some(cause) = cause {
            value["cause"] = cause.into();
        }
        if let Some(soft) = soft {
            value["soft"] = soft.into();
        }
        if let Some(technology) = technology {
            value["tech_cause"] = technology.into();
        }
        let event: Event = serde_json::from_value(value.clone())?;
        assert!(matches!(event.kind, EventKind::ChannelHangupRequest { .. }));
        assert_eq!(serde_json::to_value(event)?, value);
    }
    Ok(())
}
