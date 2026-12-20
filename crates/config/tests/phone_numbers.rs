use rusterisk_config::{Config, ConfigError, Reload};
use std::io;

const PHONES: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
"#;

fn read(text: &str) -> io::Result<Result<Config, ConfigError>> {
    let directory = tempfile::tempdir()?;
    std::fs::write(directory.path().join("rusterisk.toml"), text)?;
    let result = Config::load(directory.path());
    directory.close()?;
    Ok(result)
}

#[test]
fn two_numbers_need_only_passwords_and_no_control_service() -> io::Result<()> {
    let config = read(PHONES)?.map_err(io::Error::other)?;
    config.validate_runtime().map_err(io::Error::other)?;
    assert_eq!(config.endpoints.len(), 2);
    assert_eq!(config.auth[0].username, "101");
    assert_eq!(config.aors[1].name, "102");
    assert!(config.users.is_empty());
    assert!(!format!("{config:?}").contains("sample-"));
    let changed = read(&PHONES.replace("sample-b", "changed"))?.map_err(io::Error::other)?;
    assert_eq!(config.reload(&changed), Reload::Apply);
    let moved = read(&format!("sip = \"127.0.0.1:5070\"\n{PHONES}"))?.map_err(io::Error::other)?;
    assert_eq!(config.reload(&moved), Reload::RestartRequired);
    Ok(())
}

#[test]
fn invalid_settings_identify_the_source_without_repeating_secrets() -> io::Result<()> {
    for (text, line) in [
        ("[extensions.101]\npassword = \"sample-a\"\nextra = true", 3),
        ("[extensions.101]\npassword = \"\"", 2),
        (
            "[extensions.101]\npassword = \"sample-a\"\nbusy = \"999\"",
            3,
        ),
        (
            "[extensions.101]\npassword = \"sample-a\"\nno_answer = \"101\"",
            3,
        ),
        ("[extensions.101]\npassword = \"sample-a", 2),
    ] {
        let Err(error) = read(text)? else {
            return Err(io::Error::other("invalid phone settings accepted"));
        };
        assert_eq!(error.file, "rusterisk.toml");
        assert_eq!(error.line, line, "{error}");
        assert!(!error.reason.is_empty());
        assert!(!error.to_string().contains("sample-a"));
    }
    Ok(())
}

#[test]
fn excess_phone_group_and_app_names_point_to_the_rejected_table() -> io::Result<()> {
    for (name, options) in [
        ("extensions", "password='sample'"),
        ("groups", "members=['101']"),
        ("applications", "password='sample'\ndestinations=['101']"),
    ] {
        let mut source = String::from("[extensions.101]\npassword='phone'\n");
        let entry = |index| {
            let key = if name == "applications" {
                format!("app{index}")
            } else {
                format!("{index}")
            };
            format!("[{name}.{key}]\n{options}\n")
        };
        let count = if name == "extensions" { 63 } else { 64 };
        for index in (201..201 + count).rev() {
            source.push_str(&entry(index));
        }
        Config::from_toml(&source).map_err(io::Error::other)?;
        let line = source.lines().count() + 1;
        source.push_str(&entry(200));
        let error = Config::from_toml(&source)
            .err()
            .ok_or_else(|| io::Error::other("limit exceeded"))?;
        assert_eq!(error.line, line, "{name}: {error}");
        assert!(error.reason.contains("64"));
    }
    Ok(())
}

#[test]
fn a_registration_address_can_differ_from_the_digest_login_and_number() -> io::Result<()> {
    let phone = PHONES.replace(
        "[extensions.101]",
        "[extensions.101]\nusername = \"phone\"\naor = \"dynamic\"",
    );
    let config = Config::from_toml(&phone).map_err(io::Error::other)?;
    assert_eq!(config.endpoints[0].name, "101");
    assert_eq!(config.endpoints[0].aors, ["dynamic"]);
    assert_eq!(config.auth[0].username, "phone");
    assert_eq!(config.aors[0].name, "dynamic");
    for invalid in ["102", "", "bad name", "x@y"] {
        let error = Config::from_toml(&phone.replace("dynamic", invalid));
        assert!(matches!(error, Err(e) if e.file=="rusterisk.toml" && e.line > 1));
    }
    Ok(())
}

#[test]
fn only_the_native_file_can_configure_a_server() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    for (file, text) in [
        ("http.conf", "[general]\nbindaddr=127.0.0.1\n"),
        ("ari.conf", "[app]\ntype=user\npassword=old-password\n"),
        ("pjsip.conf", ""),
        ("rtp.conf", ""),
        ("extensions.conf", "[internal]\nexten => 101,1,Hangup()\n"),
    ] {
        std::fs::write(root.path().join(file), text)?;
    }
    let error = Config::load(root.path())
        .err()
        .ok_or_else(|| io::Error::other("Loaded legacy files"))?;
    assert_eq!(error.file, "rusterisk.toml");
    assert_eq!(error.line, 0);
    std::fs::write(root.path().join("rusterisk.toml"), PHONES)?;
    std::fs::write(root.path().join("extensions.conf"), "not a configuration")?;
    let config = Config::load(root.path()).map_err(io::Error::other)?;
    assert!(config.users.is_empty());
    Ok(())
}

#[test]
fn routing_a_call_grants_no_implicit_access_to_media() -> io::Result<()> {
    for (settings, expected) in [("", false), ("media = true", true)] {
        let text = format!("{PHONES}\n[applications.desk]\npassword = \"desk-pass\"\ndestinations = [\"101\"]\n{settings}");
        let config = read(&text)?.map_err(io::Error::other)?;
        let app = config
            .phone_routes()
            .app("desk")
            .ok_or_else(|| io::Error::other("Missing app"))?;
        assert_eq!(app.media, expected);
    }
    Ok(())
}

#[test]
fn browser_extensions_share_one_http_listener_and_can_call_desk_phones() -> io::Result<()> {
    use rusterisk_config::{Codec, Dtmf, Protocol};
    let text = format!(
        "http = \"127.0.0.1:0\"\norigins = [\"http://127.0.0.1:3000\"]\n{PHONES}webrtc = true\n"
    );
    let config = read(&text)?.map_err(io::Error::other)?;
    assert!(config.http_enabled());
    assert_eq!(config.origins, ["http://127.0.0.1:3000"]);
    assert_eq!(config.transports.len(), 2);
    assert_eq!(config.transports[1].bind, config.http.bind);
    assert_eq!(config.transports[1].protocol, Protocol::Ws);
    assert!(!config.endpoints[0].webrtc);
    assert!(config.endpoints[1].webrtc);
    assert_eq!(config.endpoints[1].codecs, [Codec::Pcmu]);
    assert_eq!(config.endpoints[1].dtmf, Dtmf::Info);
    assert!(config.phone_routes().lookup("102", "101").is_some());
    let browser_only = read(&text.replace("sample-a\"", "sample-a\"\nwebrtc = true"))?
        .map_err(io::Error::other)?;
    assert_eq!(browser_only.transports.len(), 1);
    assert_eq!(browser_only.transports[0].protocol, Protocol::Ws);
    let invalid = text.replace("http://127.0.0.1:3000", "*");
    assert!(matches!(read(&invalid)?, Err(error) if error.line == 2));
    Ok(())
}

#[test]
fn the_registration_contact_user_is_independent_of_the_login() -> io::Result<()> {
    let line = format!(
        r#"{PHONES}
[trunks.provider]
username = "account"
password = "sample"
contact = "sip:line@127.0.0.1:5070"
contact_user = "line+1"
"#
    );
    let registration = format!(
        "{line}registrar = \"sip:127.0.0.1:5070\"\naddress = \"sip:line@provider.example\""
    );
    assert!(read(&line)?.is_err());
    assert!(read(&registration.replace("line+1", "invalid name"))?.is_err());
    let config = read(&registration)?.map_err(io::Error::other)?;
    assert_eq!(config.registrations[0].contact_user, "line+1");
    assert_eq!(
        config.auth.last().map(|auth| auth.username.as_str()),
        Some("account")
    );
    Ok(())
}

#[test]
fn management_is_an_optional_account_separate_from_call_permissions() -> io::Result<()> {
    let settings = format!("http = \"127.0.0.1:0\"\n{PHONES}\n[management]\nusername = \"operator\"\npassword = \"control-pass\"\n");
    let config = read(&settings)?.map_err(io::Error::other)?;
    assert!(config.http_enabled());
    assert_eq!(config.http.bind.port(), 0);
    assert_eq!(config.users.len(), 1);
    assert_eq!(config.users[0].name, "operator");
    assert!(!config.users[0].read_only);
    assert!(!format!("{config:?}").contains("control-pass"));
    assert!(config.phone_routes().app("operator").is_none());
    let phones = read(PHONES)?.map_err(io::Error::other)?;
    assert_eq!(config.reload(&phones), Reload::RestartRequired);
    for invalid in [
        settings.replace("127.0.0.1", "0.0.0.0"),
        settings.replace("operator", "bad:name"),
        settings.replace("control-pass", ""),
        format!("{settings}\n[applications.operator]\npassword=\"control-pass\"\ndestinations=[\"102\"]"),
    ] {
        assert!(read(&invalid)?.is_err());
    }
    Ok(())
}

#[test]
fn a_phone_login_can_differ_from_its_number_without_granting_another_line() -> io::Result<()> {
    let phones = PHONES.replace("[extensions.101]", "[extensions.101]\nusername = \"alice\"");
    let config = read(&phones)?.map_err(io::Error::other)?;
    config.validate_runtime().map_err(io::Error::other)?;
    assert_eq!(config.auth[0].username, "alice");
    assert_eq!(config.endpoints[0].name, "101");
    assert_eq!(config.endpoints[0].aors, ["alice"]);
    assert_eq!(config.aors[0].name, "alice");
    let routes = config.phone_routes();
    assert!(routes.lookup("101", "102").is_some());
    assert!(routes.lookup("alice", "102").is_none());
    for invalid in ["", "102", "a b"] {
        assert!(read(&phones.replace("alice", invalid))?.is_err());
    }
    Ok(())
}

const RECEPTION: &str = r#"
[applications.reception]
password = "reception-pass"
destinations = ["101", "102"]
originate_from = ["101"]

[[routes]]
from = ["gateway"]
number = "5550100"
application = "reception"
destination = "102"
"#;

#[test]
fn only_explicit_routes_can_request_an_app_destination() -> io::Result<()> {
    let phones = format!("{PHONES}{TRUNK}{LINES}");
    let config = read(&format!("{phones}{RECEPTION}"))?.map_err(io::Error::other)?;
    assert!(config.http_enabled());
    assert!(!format!("{config:?}").contains("reception-pass"));
    assert!(config.users.is_empty());
    for bad in [
        RECEPTION.replace("application = \"reception\"", "application = \"other\""),
        RECEPTION.replace(
            "originate_from = [\"101\"]",
            "originate_from = [\"gateway\"]",
        ),
        RECEPTION.replace(
            "destinations = [\"101\", \"102\"]",
            "destinations = [\"999\"]",
        ),
        RECEPTION
            .replace(
                "destination = \"102\"",
                "trunk = \"gateway\"\nsend = \"5551200\"",
            )
            .replace("from = [\"gateway\"]", "from = [\"101\"]"),
        RECEPTION.replace("destination =", "timeout = 0\ndestination ="),
        RECEPTION.replace("application = \"reception\"", "timeout = 5"),
    ] {
        assert!(read(&format!("{phones}{bad}"))?.is_err());
    }
    Ok(())
}

#[test]
fn two_numbers_for_one_trunk_keep_distinct_destinations() -> io::Result<()> {
    let other = r#"
[[routes]]
from = ["101"]
number = "902"
trunk = "gateway"
send = "5551200"
"#;
    let config = read(&format!("{PHONES}{TRUNK}{LINES}{other}"))?.map_err(io::Error::other)?;
    let routes = config.phone_routes();
    let first = routes.lookup("101", "901");
    let second = routes.lookup("101", "902");
    assert!(first.is_some() && second.is_some());
    assert_ne!(first, second);
    Ok(())
}

#[test]
fn external_dialing_needs_an_exact_source_and_number_match() -> io::Result<()> {
    use rusterisk_config::Destination;
    let config = read(&format!("{PHONES}{TRUNK}{LINES}"))?.map_err(io::Error::other)?;
    let routes = config.phone_routes();
    for (source, dialed, expected) in [
        ("101", "102", Some(Destination::Local("102".into()))),
        ("gateway", "5550101", Some(Destination::Local("102".into()))),
        (
            "101",
            "901",
            Some(Destination::Trunk {
                dialed: "901".into(),
                trunk: "gateway".into(),
                send: "5551200".into(),
            }),
        ),
        ("gateway", "102", None),
        ("102", "901", None),
        ("101", "9010", None),
        ("101", "5550101", None),
        ("unknown", "102", None),
        ("gateway", "901", None),
    ] {
        assert_eq!(
            routes.lookup(source, dialed).map(|r| r.destination),
            expected
        );
    }
    Ok(())
}

const LINES: &str = r#"
[[routes]]
from = ["gateway"]
number = "5550101"
destination = "102"

[[routes]]
from = ["101"]
number = "901"
trunk = "gateway"
send = "5551200"
"#;

#[test]
fn invalid_external_routes_are_rejected_at_load_time() -> io::Result<()> {
    let phones = format!("{PHONES}{TRUNK}");
    read(&format!("{phones}{LINES}"))?.map_err(io::Error::other)?;
    for invalid in [
        LINES.replace("101\"]", "gateway\"]"),
        LINES.replace("101\"]", "999\"]"),
        LINES.replace("5551200", "5551200@other"),
        LINES.replace("901", "102"),
        LINES.replace("trunk = \"gateway\"", "trunk = \"unknown\""),
        LINES.replace("destination = \"102\"", "destination = \"099\""),
        LINES.replace("from = [\"101\"]", "from = []"),
        format!("{LINES}{LINES}"),
    ] {
        let Err(error) = read(&format!("{phones}{invalid}"))? else {
            return Err(io::Error::other("invalid route accepted"));
        };
        assert_eq!(error.file, "rusterisk.toml");
        assert!(error.line > 0);
    }
    Ok(())
}

#[test]
fn a_forwarding_loop_points_to_the_rule_that_closes_it() -> io::Result<()> {
    let numbers = r#"[extensions.100]
password = "sample-a"
busy = "200"
[extensions.200]
password = "sample-b"
no_answer = "600"
[groups.600]
members = ["100"]
busy = "200"
"#;
    for (text, line) in [
        (numbers.to_owned(), 9),
        (numbers.replacen("busy = \"200\"", "busy = \"600\"", 1), 6),
    ] {
        let Err(error) = read(&text)? else {
            return Err(io::Error::other("forwarding loop accepted"));
        };
        assert_eq!(error.file, "rusterisk.toml");
        assert_eq!(error.reason, "forwarding loop");
        assert_eq!(error.line, line, "{error}");
    }
    Ok(())
}

#[test]
fn every_three_number_graph_rejects_exactly_the_forwarding_loops() {
    let numbers = ["101", "102", "600"];
    let tables = [
        "[extensions.101]\npassword = \"sample-a\"\n",
        "[extensions.102]\npassword = \"sample-b\"\n",
        "[groups.600]\nmembers = [\"101\", \"102\"]\n",
    ];
    for graph in 0..3_usize.pow(6) {
        let mut choices = graph;
        let mut settings = String::new();
        let mut edges = Vec::new();
        for (from, table) in tables.iter().enumerate() {
            settings.push_str(table);
            for rule in ["busy", "no_answer"] {
                let to = (from + choices % 3) % 3;
                choices /= 3;
                if to != from {
                    settings.push_str(&format!("{rule} = \"{}\"\n", numbers[to]));
                    edges.push((from, to, settings.lines().count()));
                }
            }
        }
        // A return path through three numbers needs at most two edges.
        let direct = |a, b| edges.iter().any(|&(from, to, _)| from == a && to == b);
        let cycles = edges
            .iter()
            .filter_map(|&(from, to, line)| {
                (direct(to, from) || (0..3).any(|via| direct(to, via) && direct(via, from)))
                    .then_some(line)
            })
            .collect::<Vec<_>>();
        match Config::from_toml(&settings) {
            Ok(_) => assert!(cycles.is_empty(), "accepted graph {graph}"),
            Err(error) => {
                assert_eq!(error.reason, "forwarding loop", "graph {graph}");
                assert!(cycles.contains(&error.line), "graph {graph} at {error}");
            }
        }
    }
}

#[test]
fn a_forwarding_path_can_use_all_extensions_and_groups() -> Result<(), ConfigError> {
    let mut text = String::new();
    for index in 0..64 {
        let phone = 100 + index;
        let group = 600 + index;
        text.push_str(&format!(
            "[extensions.{phone}]\npassword = \"sample\"\nbusy = \"{group}\"\n\
             [groups.{group}]\nmembers = [\"{phone}\"]\n"
        ));
        if index < 63 {
            text.push_str(&format!("no_answer = \"{}\"\n", phone + 1));
        }
    }
    let config = Config::from_toml(&text)?;
    assert_eq!(config.endpoints.len(), 64);
    assert!(config.phone_routes().ring("663").is_some());
    text.push_str("no_answer = \"100\"\n");
    assert!(matches!(
        Config::from_toml(&text),
        Err(error) if error.reason == "forwarding loop" && error.line == text.lines().count()
    ));
    Ok(())
}

#[test]
fn extensions_and_groups_can_forward_to_other_local_numbers() -> io::Result<()> {
    let desk = format!("{PHONES}busy = \"101\"\nno_answer = \"101\"\ntimeout = 20\n");
    let group = "[groups.600]\nmembers = [\"101\", \"102\"]\nbusy = \"101\"\nno_answer = \"102\"";
    read(&format!("{desk}{group}"))?.map_err(io::Error::other)?;
    for invalid in [
        group.replace("101\", \"102", "102\", \"102"),
        group.replace("102\"]", "999\"]"),
        group.replace("600", "101"),
        group.replace("no_answer = \"102\"", "no_answer = \"600\""),
        group.replace("members =", "timeout = 0\nmembers ="),
        "[groups.600]\nmembers = []".into(),
    ] {
        assert!(read(&format!("{desk}{invalid}"))?.is_err());
    }
    let cycle = desk.replace("[extensions.102]", "busy = \"102\"\n[extensions.102]");
    assert!(read(&cycle)?.is_err());
    Ok(())
}

const TRUNK: &str = r#"
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
registrar = "sip:127.0.0.1:5070"
address = "sip:line@example.org"
"#;

#[test]
fn a_trunk_uses_its_own_registration_credentials() -> io::Result<()> {
    let config = read(&format!("{PHONES}{TRUNK}"))?.map_err(io::Error::other)?;
    assert_eq!(config.registrations.len(), 1);
    let account = &config.registrations[0];
    assert_eq!(account.name, "gateway");
    assert_eq!(account.contact_user, "line");
    assert_eq!(account.outbound_auth, "gateway");
    assert!(!config.endpoints[2].allow_transfer);
    assert_eq!(config.aors[2].max_contacts, 0);
    let fixed = TRUNK
        .split("registrar")
        .next()
        .ok_or_else(|| io::Error::other("missing contact"))?;
    let config = read(&format!("{PHONES}{fixed}"))?.map_err(io::Error::other)?;
    assert!(config.registrations.is_empty());
    for invalid in [
        TRUNK.replace("registrar = \"sip:127.0.0.1:5070\"", ""),
        TRUNK.replace("address = \"sip:line@example.org\"", ""),
        TRUNK.replace("username = \"line\"", "username = \"101\""),
        TRUNK.replace("sip:line@", "sips:line@"),
        TRUNK.replace("sip:127.0.0.1:5070", "http://localhost"),
        TRUNK.replace("gateway", "101"),
    ] {
        let Err(error) = read(&format!("{PHONES}{invalid}"))? else {
            return Err(io::Error::other("invalid trunk accepted"));
        };
        assert_eq!(error.file, "rusterisk.toml");
        assert!(error.line > 0);
    }
    Ok(())
}

#[test]
fn an_explanation_lists_every_caller_destination_and_forward() -> io::Result<()> {
    let forwards = r#"
[groups.200]
members = ["101", "102"]
timeout = 20
busy = "101"
no_answer = "102"
"#;
    let config =
        read(&format!("{PHONES}{forwards}{TRUNK}{LINES}{RECEPTION}"))?.map_err(io::Error::other)?;
    let mut output = Vec::new();
    config.phone_routes().explain(&mut output)?;
    assert_eq!(
        String::from_utf8(output).map_err(io::Error::other)?,
        "101 -> 101
101 -> 102
101 -> 200
102 -> 101
102 -> 102
102 -> 200
101 -> 901 -> gateway -> 5551200
gateway -> 5550100 -> app reception (fallback if offline or after 5s) -> 102
gateway -> 5550101 -> 102
101 rings 101 for 15s
102 rings 102 for 15s
200 rings 101, 102 for 20s, busy -> 101, no answer -> 102
"
    );
    let apps: Vec<_> = config.phone_routes().apps().map(|(name, _)| name).collect();
    assert_eq!(apps, ["reception"]);
    Ok(())
}
