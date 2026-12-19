use std::path::Path;
use xtask::signaling_address_policy::covers;

#[test]
fn covers_the_production_signaling_sources() {
    for (path, covered) in [
        ("crates/sip/src/lib.rs", true),
        ("crates/sip/src/outgoing/profile.rs", true),
        ("crates/sip/src/reachable_address.rs", false),
        ("crates/sip/src/outgoing/tests.rs", false),
        ("crates/sip/tests/identity.rs", false),
        ("crates/server/src/signaling.rs", false),
    ] {
        assert_eq!(covers(Path::new(path)), covered, "{path}");
    }
}
