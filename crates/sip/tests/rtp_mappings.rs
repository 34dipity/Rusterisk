use rusterisk_config::Codec;
use rusterisk_sip::{DtmfFormat, Session, SipError};

fn audio(formats: &str, attributes: &str) -> String {
    format!("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=call\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\nm=audio 10002 RTP/AVP {formats}\r\n{attributes}")
}

#[test]
fn a_payload_has_at_most_one_media_mapping() {
    // RFC 8866 section 6.6 binds each payload in an audio description at most once.
    let formats = [
        "PCMA/8000",
        "opus/48000/2",
        "telephone-event/8000",
        "unknown/9000",
    ];
    for first in formats {
        for second in formats {
            let source = audio(
                "0 101",
                &format!("a=rtpmap:101 {first}\r\na=rtpmap:101 {second}\r\n"),
            );
            assert!(matches!(
                Session::parse(&source, &[Codec::Pcmu]),
                Err(SipError::InvalidPacket)
            ));
            assert!(matches!(
                DtmfFormat::parse_all(&source),
                Err(SipError::InvalidPacket)
            ));
        }
    }
    for misplaced in ["a=rtpmap:101 telephone-event/8000", "a=fmtp:101 0-3"] {
        let source = audio("0 101", "").replace("m=audio", &format!("{misplaced}\r\nm=audio"));
        assert!(matches!(
            Session::parse(&source, &[Codec::Pcmu]),
            Err(SipError::InvalidPacket)
        ));
        assert!(matches!(
            DtmfFormat::parse_all(&source),
            Err(SipError::InvalidPacket)
        ));
    }
}
