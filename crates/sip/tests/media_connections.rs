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
