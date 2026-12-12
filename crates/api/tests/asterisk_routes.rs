use rusterisk_api::{ari_route, is_known_operation, AriRoute, OPERATIONS};
use std::collections::BTreeSet;

const REFERENCE: &str = include_str!("fixtures/asterisk-22.9.0-routes.tsv");
#[test]
fn every_published_ari_route_has_an_explicit_disposition() -> Result<(), String> {
    let mut identities = BTreeSet::new();
    for row in REFERENCE.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        assert_eq!(fields.len(), 4, "{row}");
        let (method, template, nickname) = (fields[0], fields[1], fields[2]);
        assert!(identities.insert((method, template, nickname)), "{row}");
        let concrete = template.split('/').skip(1).map(|segment| {
            if segment.starts_with('{') {
                "sample"
            } else {
                segment
            }
        });
        match ari_route(method, concrete) {
            AriRoute::Declared(op) => {
                assert_eq!(
                    (op.method.upper(), op.path, op.nickname),
                    (method, template, nickname)
                );
                if op.id == "events.eventWebsocket" {
                    assert_eq!((op.response, fields[3]), ("Event", "Message"));
                } else if let Some(item) = op.response.strip_suffix("[]") {
                    assert_eq!(format!("List[{item}]"), fields[3], "{row}");
                } else {
                    assert_eq!(op.response, fields[3], "{row}");
                }
            }
            AriRoute::Unsupported => assert!(
                !OPERATIONS
                    .iter()
                    .any(|op| op.method.upper() == method && op.path == template),
                "Declared operation was routed to an unavailable adapter: {row}"
            ),
            AriRoute::OtherMethods(_) | AriRoute::NotFound => {
                return Err(format!("Unclassified Asterisk operation: {row}"));
            }
        }
    }
    for op in OPERATIONS {
        assert!(
            identities.contains(&(op.method.upper(), op.path, op.nickname)),
            "{}",
            op.id
        );
    }
    Ok(())
}

#[test]
fn reserved_ari_paths_do_not_fall_back_to_channel_identifiers() {
    assert!(!is_known_operation("DELETE", "/channels/create"));
    assert!(!is_known_operation(
        "POST",
        "/channels/externalMedia/answer"
    ));
    assert!(is_known_operation("POST", "/channels/sample/answer"));
}
