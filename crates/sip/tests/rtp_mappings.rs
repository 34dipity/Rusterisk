use rusterisk_config::Codec;
use rusterisk_sip::{DtmfFormat, Session, SipError};

fn audio(formats: &str, attributes: &str) -> String {
    format!("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=call\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\nm=audio 10002 RTP/AVP {formats}\r\n{attributes}")
}

#[test]
fn explicit_assignments_take_precedence_over_static_payload_defaults() -> Result<(), SipError> {
    // RFC 3551 section 3 permits new bindings even for statically assigned numbers.
    for (payload, original, other, encoding) in [
        (0, Codec::Pcmu, Codec::Pcma, "PCMA/8000"),
        (8, Codec::Pcma, Codec::Pcmu, "PCMU/8000"),
    ] {
        let formats = payload.to_string();
        let bind = |name: &str| audio(&formats, &format!("a=rtpmap:{payload} {name}\r\n"));
        assert_eq!(
            Session::parse(&audio(&formats, ""), &[original])?.codec,
            original
        );
        let changed = Session::parse(&bind(encoding), &[original, other])?;
        assert_eq!(changed.codec, other);
        assert_eq!(changed.payload_type, payload);
        for replacement in ["L16/16000/2", "telephone-event/8000", "PCMU/9000"] {
            assert!(matches!(
                Session::parse(&bind(replacement), &[original]),
                Err(SipError::Unsupported)
            ));
        }
    }
    let fallback = audio("0 8", "a=rtpmap:0 other/8000\r\n");
    assert_eq!(
        Session::parse(&fallback, &[Codec::Pcmu, Codec::Pcma])?.codec,
        Codec::Pcma
    );
    Ok(())
}

#[test]
fn opus_uses_the_required_rtp_clock_and_channel_count_even_for_mono_audio() -> Result<(), SipError>
{
    // RFC 7587 section 7 specifies the mapping independently of the encoded audio.
    for name in ["opus/48000/1", "opus/48000", "opus/16000/2", "OPUS/8000/1"] {
        let attributes = format!("a=rtpmap:111 {name}\r\n");
        assert!(
            matches!(
                Session::parse(&audio("111", &attributes), &[Codec::Opus]),
                Err(SipError::Unsupported)
            ),
            "{name}"
        );
        let other = Session::parse(&audio("111 0", &attributes), &[Codec::Opus, Codec::Pcmu])?;
        assert_eq!(other.codec, Codec::Pcmu);
    }
    let mono = audio(
        "111",
        "a=rtpmap:111 OpUs/48000/2\r\na=fmtp:111 stereo=0\r\n",
    );
    let session = Session::parse(&mono, &[Codec::Opus])?;
    assert_eq!(session.codec, Codec::Opus);
    assert!(session
        .answer("127.0.0.1:10004".parse()?, 7)?
        .contains("a=rtpmap:111 opus/48000/2\r\n"));
    Ok(())
}

#[test]
fn every_payload_number_stays_below_128() -> Result<(), SipError> {
    let attributes =
        |payload: u8| format!("a=rtpmap:{payload} opus/48000/2\r\na=fmtp:{payload} stereo=0\r\n");
    let last = Session::parse(&audio("127", &attributes(127)), &[Codec::Opus])?;
    assert_eq!(last.payload_type, 127);
    for source in [
        audio("0 128", ""),
        audio("0", "a=rtpmap:128 opus/48000/2\r\n"),
        audio("0", "a=fmtp:128 stereo=0\r\n"),
    ] {
        assert!(matches!(
            Session::parse(&source, &[Codec::Pcmu]),
            Err(SipError::InvalidPacket)
        ));
    }
    Ok(())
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
