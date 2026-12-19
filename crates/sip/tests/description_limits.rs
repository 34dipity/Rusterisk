use rusterisk_config::Codec;
use rusterisk_sip::{Session, SipError, MAX_MESSAGE};

const AUDIO: &str = "v=0\r\nc=IN IP4 127.0.0.1\r\n";

fn parsed(description: &str, codec: Codec) -> Result<(Codec, u8), SipError> {
    Session::parse(description, &[codec]).map(|session| (session.codec, session.payload_type))
}

#[test]
fn a_description_can_fill_one_message() -> Result<(), SipError> {
    let shortest = format!("{AUDIO}m=audio 4000 RTP/AVP 0\r\na=");
    let longest = format!("{shortest:x<MAX_MESSAGE$}");
    assert_eq!(parsed(&longest, Codec::Pcmu)?, (Codec::Pcmu, 0));
    assert!(matches!(
        parsed(&format!("{longest}x"), Codec::Pcmu),
        Err(SipError::Capacity)
    ));
    Ok(())
}
