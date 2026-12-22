use rusterisk_config::Codec;
use rusterisk_sip::{Direction, Session, SipError};

fn parse(session: &str, media: &str) -> Result<Session, SipError> {
    let source = format!("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=call\r\n{session}t=0 0\r\nm=audio 10002 RTP/AVP 0\r\n{media}");
    Session::parse(&source, &[Codec::Pcmu])
}

const LOCAL: &str = "c=IN IP4 127.0.0.1\r\n";
const UNSPECIFIED: &str = "c=IN IP4 0.0.0.0\r\n";

#[test]
fn a_media_connection_overrides_the_session_without_changing_the_answer_direction(
) -> Result<(), SipError> {
    // RFC 6337 section 5.4 separates a placeholder destination from the direction.
    for (session, media, expected) in [
        (LOCAL, UNSPECIFIED, "0.0.0.0:10002"),
        (UNSPECIFIED, LOCAL, "127.0.0.1:10002"),
        (UNSPECIFIED, "", "0.0.0.0:10002"),
        ("", UNSPECIFIED, "0.0.0.0:10002"),
    ] {
        let call = parse(session, &format!("{media}a=recvonly\r\n"))?;
        assert_eq!(call.remote, expected.parse()?);
        assert_eq!(call.direction, Direction::RecvOnly);
        let answer = call.answer("127.0.0.1:10004".parse()?, 7)?;
        assert!(answer.contains("a=sendonly\r\n"));
    }
    Ok(())
}

#[test]
fn a_connection_must_match_its_declared_unicast_address_family() -> Result<(), SipError> {
    for invalid in [
        "c=IN IP6 192.0.2.1\r\n",
        "c=IN IP4 ::1\r\n",
        "c=IN IP4 233.252.0.1\r\n",
        "c=IN IP4 233.252.0.1/\r\n",
        "c=IN IP4 233.252.0.1/256\r\n",
        "c=IN IP4 233.252.0.1/007\r\n",
        "c=IN IP4 233.252.0.1/1/0\r\n",
        "c=IN IP4 192.0.2.1/24\r\n",
        "c=IN IP6 ff15::1/+3\r\n",
        "c=IN IP6 ff15::1/03\r\n",
        "c=IN IP6 ff15::1/3/1\r\n",
        "c=IN IP6 2001:db8::1/64\r\n",
        "c=IN other 192.0.2.1\r\n",
        "c=other IP4 192.0.2.1\r\n",
    ] {
        for (session, media) in [(LOCAL, invalid), (invalid, LOCAL)] {
            assert_eq!(
                parse(session, media).map_err(|_| invalid).err(),
                Some(invalid)
            );
        }
    }
    let call = parse(LOCAL, "c=IN IP6 2001:db8::1\r\n")?;
    assert_eq!(call.remote, "[2001:db8::1]:10002".parse()?);
    Ok(())
}

/// `RFC 8866` section 5.7 gives the media connection precedence over the session.
#[test]
fn a_media_connection_replaces_a_multicast_session_connection() {
    for multicast in [
        "c=IN IP4 233.252.0.1/127\r\n",
        "c=IN IP4 233.252.0.1/255\r\n",
        "c=IN IP4 233.252.0.1/0/3\r\n",
        "c=IN IP6 ff15::1\r\n",
        "c=IN IP6 ff15::1/3\r\n",
    ] {
        assert!(parse(multicast, LOCAL).is_ok_and(|call| call.remote.ip().is_loopback()));
        for (session, media) in [(multicast, ""), (LOCAL, multicast)] {
            assert!(matches!(parse(session, media), Err(SipError::Unsupported)));
        }
    }
}

#[test]
fn the_ipv6_placeholder_is_a_name_under_the_invalid_domain() -> Result<(), SipError> {
    // RFC 6157 section 4.1 specifies a name beneath .invalid for the IPv6 placeholder.
    for name in ["hold.invalid", "A-1.voice.INVALID.", "0.invalid"] {
        let call = parse("", &format!("c=IN IP6 {name}\r\n"))?;
        assert_eq!(call.remote, "[::]:10002".parse()?);
        assert_eq!(call.direction, Direction::SendRecv);
        let answer = call.answer("[::1]:10004".parse()?, 7)?;
        assert!(answer.contains("c=IN IP6 ::1\r\n"));
        assert!(answer.contains("a=sendrecv\r\n"));
    }
    for invalid in [
        "::",
        "invalid",
        ".invalid",
        "hold..invalid",
        "-hold.invalid",
        "hold-.invalid",
        "missing.invalid.example",
        "a.invalid..",
        "hold.invalid/2",
        "a b.invalid",
    ] {
        assert!(
            parse("", &format!("c=IN IP6 {invalid}\r\n")).is_err(),
            "{invalid}"
        );
    }
    assert!(parse("", "c=IN IP4 hold.invalid\r\n").is_err());
    Ok(())
}

#[path = "support/webrtc.rs"]
mod descriptions;

#[test]
fn ice_can_use_an_unspecified_default_destination_on_port_nine() -> Result<(), SipError> {
    // RFC 8839 section 4.3.2 permits a default destination without candidates.
    for (connection, remote) in [("IP4 0.0.0.0", "0.0.0.0:9"), ("IP6 ::", "[::]:9")] {
        let body = descriptions::offer().replace("IP4 0.0.0.0", connection);
        let session = Session::parse(&body, &[Codec::Pcmu])?;
        assert_eq!(session.remote, remote.parse()?);
        assert_eq!(session.direction, Direction::SendRecv);
    }
    let ice = descriptions::offer().replace("IP4 0.0.0.0", "IP6 ::");
    let plain =
        "v=0\r\no=- 1 1 IN IP6 ::1\r\ns=call\r\nc=IN IP6 ::\r\nt=0 0\r\nm=audio 9 RTP/AVP 0\r\n";
    for refused in [ice.replace("m=audio 9 ", "m=audio 10002 "), plain.into()] {
        assert!(matches!(
            Session::parse(&refused, &[Codec::Pcmu]),
            Err(SipError::Unsupported)
        ));
    }
    Ok(())
}

#[test]
fn a_plain_answer_uses_the_effective_address_family_and_a_control_port() -> Result<(), SipError> {
    let v4 = parse(LOCAL, "")?;
    let v6 = parse(LOCAL, "c=IN IP6 ::1\r\n")?;
    for (session, valid, invalid, last) in [
        (&v4, "127.0.0.1:10004", "[::1]:10004", "127.0.0.1:65535"),
        (&v6, "[::1]:10004", "127.0.0.1:10004", "[::1]:65535"),
    ] {
        let body = session.answer(valid.parse()?, 7)?;
        assert_eq!(
            Session::parse(&body, &[Codec::Pcmu])?.remote,
            valid.parse()?
        );
        for refused in [invalid, last] {
            assert!(matches!(
                session.answer(refused.parse()?, 7),
                Err(SipError::Unsupported)
            ));
        }
    }
    Ok(())
}

#[test]
fn a_second_unicast_connection_at_one_level_never_replaces_the_first() {
    // RFC 8866 section 5.7 allows multiple media addresses only for layered multicast.
    for first in [LOCAL, UNSPECIFIED] {
        for second in [LOCAL, UNSPECIFIED] {
            let repeated = format!("{first}{second}");
            for (session, media) in [
                (repeated.as_str(), ""),
                (repeated.as_str(), LOCAL),
                ("", repeated.as_str()),
                (UNSPECIFIED, repeated.as_str()),
            ] {
                assert!(matches!(
                    parse(session, media),
                    Err(SipError::InvalidPacket)
                ));
            }
        }
    }
    assert!(matches!(parse("", ""), Err(SipError::InvalidPacket)));
}
