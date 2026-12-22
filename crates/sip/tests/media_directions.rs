use rusterisk_config::Codec;
use rusterisk_sip::{Direction, Session, SipError};

const ATTRIBUTES: [(&str, Direction); 4] = [
    ("a=sendrecv\r\n", Direction::SendRecv),
    ("a=sendonly\r\n", Direction::SendOnly),
    ("a=recvonly\r\n", Direction::RecvOnly),
    ("a=inactive\r\n", Direction::Inactive),
];

fn parse(session: &str, media: &str) -> Result<Session, SipError> {
    let description = format!("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=call\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\n{session}m=audio 10002 RTP/AVP 0\r\n{media}");
    Session::parse(&description, &[Codec::Pcmu])
}

#[test]
fn peer_permissions_and_generated_answers_use_opposite_perspectives() -> Result<(), SipError> {
    use rusterisk_core::PeerMediaDirection;

    for (offer, peer, answer) in [
        (
            "a=sendrecv\r\n",
            PeerMediaDirection::SendReceive,
            "a=sendrecv",
        ),
        ("a=sendonly\r\n", PeerMediaDirection::SendOnly, "a=recvonly"),
        (
            "a=recvonly\r\n",
            PeerMediaDirection::ReceiveOnly,
            "a=sendonly",
        ),
        ("a=inactive\r\n", PeerMediaDirection::Inactive, "a=inactive"),
    ] {
        let session = parse("a=sendonly\r\n", offer)?;
        assert_eq!(PeerMediaDirection::from(session.direction), peer);
        let body = session.answer("127.0.0.1:10004".parse()?, 5)?;
        let directions: Vec<_> = body
            .lines()
            .filter(|line| {
                ATTRIBUTES
                    .iter()
                    .any(|(attribute, _)| attribute.trim_end() == *line)
            })
            .collect();
        assert_eq!(directions, [answer]);
    }
    Ok(())
}

#[test]
fn value_attributes_cannot_disguise_a_direction_property() -> Result<(), SipError> {
    // RFC 8866 section 5.13 distinguishes properties and unknown extensions.
    for (attribute, _) in ATTRIBUTES {
        for value in ["", "off", "sendrecv"] {
            let invalid = format!("{}:{value}\r\n", attribute.trim_end());
            assert!(matches!(parse(&invalid, ""), Err(SipError::InvalidPacket)));
            assert!(matches!(parse("", &invalid), Err(SipError::InvalidPacket)));
        }
    }
    assert_eq!(
        parse("a=recvonly\r\n", "a=sendonly-extension:on\r\n")?.direction,
        Direction::RecvOnly
    );
    Ok(())
}

#[test]
fn each_level_accepts_only_one_direction_even_if_another_level_overrides_it() {
    // RFC 8866 section 6.7 limits each level independently.
    for (first, _) in ATTRIBUTES {
        for (second, _) in ATTRIBUTES {
            let repeated = format!("{first}a=unknown:ignored\r\n{second}");
            for (session, media) in [
                (repeated.as_str(), ""),
                (repeated.as_str(), "a=inactive\r\n"),
                ("", repeated.as_str()),
                ("a=inactive\r\n", repeated.as_str()),
            ] {
                assert!(
                    matches!(parse(session, media), Err(SipError::InvalidPacket)),
                    "session {session:?}, media {media:?}"
                );
            }
        }
    }
}

#[test]
fn media_overrides_session_and_an_absent_direction_defaults_to_two_way_audio(
) -> Result<(), SipError> {
    assert_eq!(parse("", "")?.direction, Direction::SendRecv);
    for (session, inherited) in ATTRIBUTES {
        assert_eq!(parse(session, "")?.direction, inherited);
        for (media, selected) in ATTRIBUTES {
            assert_eq!(parse("", media)?.direction, selected);
            assert_eq!(parse(session, media)?.direction, selected);
        }
    }
    Ok(())
}
