use rusterisk_config::{
    Config, ConfigError, Protocol, RegistrarUri, RegistrationAddress, RegistrationUriError,
};

fn source(server: &str, client: &str) -> String {
    format!("extensions.101={{password='sample'}}\n[trunks.provider]\nusername='account'\npassword='sample'\nregistrar={server:?}\naddress={client:?}\ncontact='sip:line@127.0.0.1:5070'\n")
}

fn refused(server: &str, client: &str, line: usize) {
    let result = Config::from_toml(&source(server, client));
    assert!(
        matches!(result, Err(error) if error.file == "rusterisk.toml" && error.line == line),
        "server={server:?}, client={client:?}"
    );
}

#[test]
fn registrar_and_address_roles_reject_user_information_and_passwords() {
    for server in [
        "sip:account@provider.example",
        "sip:account:sample@provider.example",
        "sip:@provider.example",
    ] {
        refused(server, "sip:account@provider.example", 5);
    }
    for client in [
        "sip:account:sample@provider.example",
        "sip:account:@provider.example",
        "sip:@provider.example",
        "sip:account@other@provider.example",
    ] {
        refused("sip:provider.example", client, 6);
    }
}

#[test]
fn malformed_uri_boundaries_and_percent_escapes_keep_the_option_position() {
    for server in [
        "",
        "provider.example",
        "http://provider.example",
        "sip:",
        "<sip:provider.example>",
        "sip:provider.example/path",
        "sip:provider.example#fragment",
        "sip:provider.example:invalid",
        "sip:provider.example:0",
        "sip:provider.example:65536",
        "sip:[::1]ignored",
        "sip:2001:db8::1",
        "sip:provider..example",
        "sip:-provider.example",
        "sip:provider_example",
        "sip:provider%2eexample",
        "sip:provider.example;",
        "sip:provider.example;;extension=value",
        "sip:provider.example;extension=",
        "sip:provider.example;extension=%zz",
        "sip:provider.example;extension=one;Extension=two",
    ] {
        refused(server, "sip:account@provider.example", 5);
    }
    for client in [
        "sip:account%zz@provider.example",
        "sip:account%@provider.example",
        "sip:account%1@provider.example",
        "sip:two accounts@provider.example",
        "sip:account\\value@provider.example",
        "sip:account@provider.example?subject=value",
    ] {
        refused("sip:provider.example", client, 6);
    }
}

#[test]
fn unsupported_uri_effects_fail_before_network_setup() {
    for server in [
        "sip:provider.example?subject=value",
        "sip:provider.example;maddr=192.0.2.1",
        "sip:provider.example;ttl=2",
        "sip:provider.example;method=REGISTER",
        "sip:provider.example;lr",
        "sip:provider.example;transport=tcp",
        "sips:provider.example",
    ] {
        refused(server, "sip:account@provider.example", 5);
    }
    for client in [
        "sip:account@provider.example:5060",
        "sip:account@provider.example;transport=udp",
        "sip:account@provider.example;maddr=192.0.2.1",
        "sip:account@provider.example;method=REGISTER",
        "sip:account@provider.example;lr",
        "sips:account@provider.example",
    ] {
        refused("sip:provider.example", client, 6);
    }
}

#[test]
fn oversized_uris_are_refused_at_the_option() {
    let server = format!("sip:{}", "a".repeat(2048));
    refused(&server, "sip:account@provider.example", 5);
    let client = format!("sip:{}@provider.example", "a".repeat(2048));
    refused("sip:provider.example", &client, 6);
}

#[test]
fn constructors_preserve_original_octets_and_distinguish_registrar_transport(
) -> Result<(), RegistrationUriError> {
    for (protocol, source) in [
        (Protocol::Udp, "SIP:Provider.Example:05060;transport=UDP"),
        (Protocol::Udp, "sip:192.0.2.1:5060"),
        (Protocol::Tcp, "sip:[2001:db8::1]:5070;transport=tcp"),
        (Protocol::Tls, "sips:provider.example;transport=tcp"),
        (Protocol::Tls, "sip:provider.example;transport=tcp"),
        (Protocol::Udp, "sip:provider.example;extension=one%20two"),
    ] {
        let uri = RegistrarUri::parse(protocol, source)?;
        assert_eq!(uri.as_str(), source);
        assert_eq!(uri.protocol(), protocol);
    }
    for source in [
        "sip:%61ccount@Provider.Example",
        "sip:account@192.0.2.1",
        "sip:account@[2001:db8::1]",
        "sip:account;phone-context=local@provider.example;user=phone",
        "sips:account@provider.example;extension=one%20two",
        "sip:provider.example",
    ] {
        let uri = RegistrationAddress::parse(source)?;
        assert_eq!(uri.as_str(), source);
        assert_eq!(uri.is_secure(), source.starts_with("sips:"));
    }
    Ok(())
}

#[test]
fn checked_constructors_reject_untrimmed_inputs_and_unimplemented_effects() {
    for source in [
        " sip:provider.example",
        "sip:provider.example ",
        "sip:provider.example\r\n",
        "sip:provider.example;transport",
        "sip:provider.example;TRANSPORT=udp;transport=udp",
        "sip:provider.example;transport=udp;trans%70ort=udp",
    ] {
        assert!(RegistrarUri::parse(Protocol::Udp, source).is_err());
    }
    for protocol in [Protocol::Ws, Protocol::Wss] {
        assert_eq!(
            RegistrarUri::parse(protocol, "sip:provider.example"),
            Err(RegistrationUriError::Unsupported)
        );
    }
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, "sips:provider.example"),
        Err(RegistrationUriError::TransportConflict)
    );
}

#[test]
fn uri_capacity_counts_original_octets_before_component_parsing() -> Result<(), RegistrationUriError>
{
    let prefix = "sip:provider.example;extension=";
    let source = format!("{prefix}{}", "a".repeat(2048 - prefix.len()));
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, &source)?.as_str(),
        source
    );
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, &format!("{source}a")),
        Err(RegistrationUriError::Capacity)
    );
    let prefix = "sip:account@provider.example;extension=";
    let source = format!("{prefix}{}", "a".repeat(2048 - prefix.len()));
    assert_eq!(RegistrationAddress::parse(&source)?.as_str(), source);
    assert_eq!(
        RegistrationAddress::parse(&format!("{source}a")),
        Err(RegistrationUriError::Capacity)
    );
    Ok(())
}

#[test]
fn registrar_brackets_are_reserved_for_ipv6_references() {
    for source in [
        "sip:[192.0.2.1]",
        "sip:[192.0.2.1]:5060",
        "sip:[192.0.2.1]ignored",
    ] {
        assert!(
            RegistrarUri::parse(Protocol::Udp, source).is_err(),
            "{source}"
        );
    }
}

#[test]
fn address_brackets_are_reserved_for_ipv6_references() {
    for source in ["sip:account@[192.0.2.1]", "sip:account@[192.0.2.1]ignored"] {
        assert!(RegistrationAddress::parse(source).is_err(), "{source}");
    }
}

#[test]
fn escaped_reserved_parameter_names_remain_distinct_from_literal_names(
) -> Result<(), RegistrationUriError> {
    let source = "sip:provider.example;+name=one;%2Bname=two";
    assert_eq!(RegistrarUri::parse(Protocol::Udp, source)?.as_str(), source);
    let source = "sip:account@provider.example;+name=one;%2Bname=two";
    assert_eq!(RegistrationAddress::parse(source)?.as_str(), source);
    assert!(
        RegistrarUri::parse(Protocol::Udp, "sip:provider.example;name=one;n%61me=two").is_err()
    );
    Ok(())
}

#[test]
fn a_trunk_preserves_checked_registration_uri_octets() -> Result<(), ConfigError> {
    let server = "sip:Provider.Example;transport=udp";
    let client = "sip:%61ccount@provider.example;user=phone";
    let config = Config::from_toml(&source(server, client))?;
    assert_eq!(config.registrations[0].server_uri.as_str(), server);
    assert_eq!(config.registrations[0].client_uri.as_str(), client);
    Ok(())
}

#[test]
fn a_domain_label_can_have_63_octets() -> Result<(), RegistrationUriError> {
    let source = |length| format!("sip:{}.example", "a".repeat(length));
    let longest = source(63);
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, &longest)?.as_str(),
        longest
    );
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, &source(64)),
        Err(RegistrationUriError::Invalid)
    );
    Ok(())
}

#[test]
fn a_user_parameter_needs_a_token() {
    for parameter in ["user", "user=pho:ne"] {
        let source = format!("sip:account@provider.example;{parameter}");
        assert_eq!(
            RegistrationAddress::parse(&source),
            Err(RegistrationUriError::Invalid),
            "{source}"
        );
    }
}

#[test]
fn a_registrar_needs_a_unicast_address() {
    for source in ["sip:0.0.0.0", "sip:[::]", "sip:224.0.0.1", "sip:[ff02::1]"] {
        assert_eq!(
            RegistrarUri::parse(Protocol::Udp, source),
            Err(RegistrationUriError::Invalid),
            "{source}"
        );
    }
}

#[test]
fn an_ipv6_port_needs_digits() -> Result<(), RegistrationUriError> {
    let source = "sip:[2001:db8::1]:5060";
    assert_eq!(RegistrarUri::parse(Protocol::Udp, source)?.as_str(), source);
    for source in [
        "sip:[2001:db8::1]:",
        "sip:[2001:db8::1]:5o60",
        "sip:[2001:db8::1]:+5060",
    ] {
        assert_eq!(
            RegistrarUri::parse(Protocol::Udp, source),
            Err(RegistrationUriError::Invalid),
            "{source}"
        );
    }
    Ok(())
}

#[test]
fn an_empty_header_list_is_unsupported() {
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, "sip:provider.example?"),
        Err(RegistrationUriError::Unsupported)
    );
}

#[test]
fn a_domain_can_have_253_octets() -> Result<(), RegistrationUriError> {
    let source = |last| format!("sip:{}{}", "a23456789.".repeat(25), "b".repeat(last));
    let longest = source(3);
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, &longest)?.as_str(),
        longest
    );
    assert_eq!(
        RegistrarUri::parse(Protocol::Udp, &source(4)),
        Err(RegistrationUriError::Invalid)
    );
    Ok(())
}

#[test]
fn an_escaped_letter_has_the_same_value_in_either_case() -> Result<(), RegistrationUriError> {
    for escape in ["%6e", "%6E"] {
        let source = format!("sip:provider.example;name=one;{escape}ote=two");
        assert_eq!(
            RegistrarUri::parse(Protocol::Udp, &source)?.as_str(),
            source
        );
        let repeated = format!("sip:provider.example;name=one;{escape}ame=two");
        assert_eq!(
            RegistrarUri::parse(Protocol::Udp, &repeated),
            Err(RegistrationUriError::Invalid),
            "{repeated}"
        );
    }
    Ok(())
}
