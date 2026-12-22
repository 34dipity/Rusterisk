use std::path::Path;
use xtask::signaling_address_policy::{covers, inspect};

fn rules(source: &str) -> Result<Vec<&'static str>, syn::Error> {
    Ok(inspect(source)?
        .into_iter()
        .map(|finding| finding.rule)
        .collect())
}

#[test]
fn rejects_an_unchecked_local_address() -> Result<(), syn::Error> {
    for source in [
        "fn answer(local: SocketAddr) {}",
        "fn answer(local: std::net::SocketAddr) {}",
        "fn answer(local: Option<&SocketAddr>) {}",
        "fn answer(local: impl Into<SocketAddr>) {}",
        "fn answer(local: IpAddr) {}",
        "fn answer((local, port): (Ipv4Addr, u16)) {}",
        "impl Engine { fn answer(&self, local: SocketAddr) {} }",
        "trait Answer { fn answer(&self, local: SocketAddr); }",
        "fn answer() { let local: SocketAddr = address(); }",
        "fn answer() { let write = |local: SocketAddr| contact(local); }",
        "struct Incoming { local: SocketAddr }",
        "enum Call { Incoming { local: SocketAddr } }",
        "enum Call { Incoming(SocketAddr) }",
        "struct Local(SocketAddr);",
    ] {
        assert_eq!(rules(source)?, ["unchecked-local-address"], "{source}");
    }
    Ok(())
}

#[test]
fn rejects_an_alias_that_hides_a_raw_address() -> Result<(), syn::Error> {
    for source in [
        "use std::net::SocketAddr as Local;",
        "use std::{net::{IpAddr as Local}, fmt};",
        "type Local = std::net::SocketAddr;",
    ] {
        assert_eq!(rules(source)?, ["unchecked-local-address"], "{source}");
    }
    Ok(())
}

#[test]
fn rejects_a_listener_setting_that_could_reach_a_message() -> Result<(), syn::Error> {
    for source in [
        "fn contact(transport: &Transport) { let signaling = transport.bind; }",
        "fn contact(transport: &Transport) { write(&transport.bind); }",
        "fn contact(transport: &Transport) { write(transport.bind.ip()); }",
        "fn contact(transport: &Transport) { write(transport.external_media_address); }",
        "fn contact(transport: &Transport) { let Transport { bind, .. } = transport; }",
        r#"fn contact(transport: &Transport) { let text = format!("<sip:{}>", transport.bind); }"#,
    ] {
        assert_eq!(rules(source)?, ["unchecked-local-address"], "{source}");
    }
    Ok(())
}

#[test]
fn permits_a_listener_setting_in_a_comparison_or_the_checked_constructor() -> Result<(), syn::Error>
{
    for source in [
        "fn publish(requested: SocketAddr, bound: SocketAddr) { if transport.bind != requested { return; } transport.bind = bound; }",
        "fn listening(transport: &Transport) { ReachableAddress::new(transport.bind).ok(); }",
    ] {
        assert!(rules(source)?.is_empty(), "{source}");
    }
    Ok(())
}

#[test]
fn ignores_a_local_address_in_a_test() -> Result<(), syn::Error> {
    for source in [
        "#[cfg(test)] mod tests { fn answer(local: SocketAddr) {} }",
        "#[cfg(test)] fn answer(local: SocketAddr) {}",
        "impl Engine { #[cfg(test)] fn answer(&self, local: SocketAddr) {} }",
    ] {
        assert!(rules(source)?.is_empty(), "{source}");
    }
    Ok(())
}

#[test]
fn permits_checked_addresses_and_peers() -> Result<(), syn::Error> {
    for source in [
        "fn answer(local: ReachableAddress) {}",
        "fn receive(bytes: &[u8], peer: SocketAddr) {}",
        "fn originate(resolved_peer: Option<SocketAddr>) {}",
        "struct Session { remote: SocketAddr }",
        "enum Destination { Registered(SocketAddr) }",
        "enum Connection { Numeric(IpAddr), DeferredIpv6 }",
        "impl Route { fn peer(&self) -> SocketAddr { self.peer } }",
        "use std::net::{IpAddr, SocketAddr};",
        "fn matches(host: &Host) -> bool { matches!(host, Host::IpAddr(_)) }",
    ] {
        assert_eq!(rules(source)?.len(), 0, "{source}");
    }
    Ok(())
}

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
