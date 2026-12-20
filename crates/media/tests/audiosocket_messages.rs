use rusterisk_media::{AudioSocket, AudioSocketDecoder, Frame, MediaError, MAX_SAMPLES};

const HEADER: usize = 3;

fn message(kind: u8, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(payload.len()).unwrap_or(u16::MAX);
    let mut bytes = Vec::from([kind]);
    bytes.extend(length.to_be_bytes());
    bytes.extend(payload);
    bytes
}

#[test]
fn each_message_kind_accepts_only_its_own_payload() {
    assert_eq!(
        AudioSocket::parse(&message(0, &[])),
        Ok(AudioSocket::Terminate)
    );
    for digit in *b"0123456789*#ABCD" {
        let parsed = AudioSocket::parse(&message(3, &[digit]));
        assert_eq!(parsed, Ok(AudioSocket::Dtmf(digit)));
    }
    for (kind, payload) in [
        (0, &[0][..]),
        (1, &[7; 15]),
        (1, &[7; 17]),
        (3, &[]),
        (3, b"12"),
        (3, b"E"),
        (3, b"a"),
        (0x10, &[]),
        (0x10, &[1, 2, 3]),
        (0x17, &[1, 2]),
    ] {
        let parsed = AudioSocket::parse(&message(kind, payload));
        assert!(parsed.is_err(), "{kind} {payload:?}");
    }
}

#[test]
fn a_message_declares_its_exact_length() {
    let mut bytes = message(0x10, &[1, 2, 3, 4]);
    assert!(AudioSocket::parse(&bytes).is_ok());
    bytes.push(0);
    assert!(AudioSocket::parse(&bytes).is_err());
    bytes.truncate(bytes.len() - 2);
    assert_eq!(AudioSocket::parse(&bytes), Err(MediaError::InvalidPacket));
}

#[test]
fn the_decoder_holds_the_largest_message_and_no_larger_one() -> Result<(), MediaError> {
    let samples = [0x0102; MAX_SAMPLES];
    let audio = AudioSocket::Audio(Frame::new(&samples, 48000)?);
    let bytes = audio.encode()?;
    assert_eq!(bytes.len(), HEADER + 2 * MAX_SAMPLES);
    let mut decoder = AudioSocketDecoder::new();
    assert_eq!(decoder.push(&bytes)?, (bytes.len(), Some(audio)));
    let larger = message(0x16, &vec![0; 2 * MAX_SAMPLES + 1]);
    assert_eq!(decoder.push(&larger), Err(MediaError::Capacity));
    Ok(())
}
