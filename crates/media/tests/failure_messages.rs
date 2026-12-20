use rusterisk_media::{MediaError, OpusCodec, MAX_PACKET};

#[test]
fn each_failure_names_its_own_cause() {
    let cause = || "cause".to_owned();
    for (failure, message) in [
        (MediaError::Capacity, "media capacity exceeded"),
        (MediaError::ServiceClosed, "media service closed"),
        (MediaError::InvalidFrame, "invalid audio frame"),
        (MediaError::InvalidPacket, "invalid media packet"),
        (MediaError::InvalidRoute, "invalid media route"),
        (MediaError::UnknownStream, "unknown media stream"),
        (MediaError::Unsupported, "unsupported media format"),
        (MediaError::Codec(cause()), "codec: cause"),
        (MediaError::Transport(cause()), "transport: cause"),
        (MediaError::Control(cause()), "RTCP: cause"),
    ] {
        assert_eq!(failure.to_string(), message);
    }
}

#[test]
fn a_codec_decodes_one_frame_from_at_most_one_datagram() -> Result<(), MediaError> {
    const LARGEST: usize = MAX_PACKET - 12;
    const ONE_PADDED_FRAME: [u8; 2] = [0x7b, 0x41];
    const WITHOUT_PADDING: [u8; 2] = [0x78, 0];
    let padded = |length: usize| {
        let padding = length - ONE_PADDED_FRAME.len() - 1;
        let mut packet = Vec::from(ONE_PADDED_FRAME);
        packet.extend(std::iter::repeat_n(255, padding / 255));
        packet.push((padding % 255) as u8);
        packet.resize(length, 0);
        packet
    };
    let mut codec = OpusCodec::new()?;
    for accepted in [&WITHOUT_PADDING[..], &padded(258), &padded(LARGEST)] {
        assert_eq!(codec.decode(accepted)?.samples().len(), 960);
    }
    for refused in [Vec::new(), padded(LARGEST + 1)] {
        assert_eq!(codec.decode(&refused), Err(MediaError::Capacity));
    }
    let two_frames = [0x79, 0, 0];
    assert_eq!(codec.decode(&two_frames), Err(MediaError::Capacity));
    Ok(())
}
