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
    let samples = [1, 2, 3, 4, 5, 6, 7, 8];
    let declared = message(0x10, &samples[..4]);
    for received in [2, 3, 4, 5, 6] {
        let bytes = [&declared[..HEADER], &samples[..received]].concat();
        let parsed = AudioSocket::parse(&bytes);
        assert_eq!(parsed.is_ok(), received == 4, "{received}");
    }
    let larger = message(0x16, &vec![0; 2 * MAX_SAMPLES + 2]);
    assert_eq!(AudioSocket::parse(&larger), Err(MediaError::InvalidPacket));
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
