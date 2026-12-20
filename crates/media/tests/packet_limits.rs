use rusterisk_media::{MediaError, RtpPacket, Srtp, MAX_PACKET};

const HEADER: usize = 12;
const TAG: usize = 16;

fn extended(profile: u16, elements: &[u8]) -> Vec<u8> {
    let words = u16::try_from(elements.len() / 4).unwrap_or(u16::MAX);
    let mut bytes = Vec::from([0x90, 0, 0, 1, 0, 0, 0, 160, 0, 0, 0, 7]);
    bytes.extend(profile.to_be_bytes());
    bytes.extend(words.to_be_bytes());
    bytes.extend(elements);
    bytes.push(0x55);
    bytes
}

#[test]
fn the_largest_packet_keeps_its_whole_payload() -> Result<(), MediaError> {
    let payload = [0x55; MAX_PACKET - HEADER];
    let packet = RtpPacket::new(127, 1, 160, 7, &payload)?;
    let encoded = packet.encode()?;
    assert_eq!(encoded.len(), MAX_PACKET);
    assert_eq!(RtpPacket::parse(&encoded)?.payload(), payload);
    Ok(())
}

#[test]
fn one_more_byte_than_the_largest_packet_is_refused() {
    let payload = [0x55; MAX_PACKET - HEADER + 1];
    let built = RtpPacket::new(0, 1, 160, 7, &payload);
    assert_eq!(built, Err(MediaError::Capacity));
    let mut bytes = Vec::from([0x80, 0, 0, 1, 0, 0, 0, 160, 0, 0, 0, 7]);
    bytes.extend(payload);
    assert_eq!(RtpPacket::parse(&bytes), Err(MediaError::InvalidPacket));
}

#[test]
fn a_payload_type_uses_seven_bits() {
    assert!(RtpPacket::new(127, 1, 160, 7, &[0]).is_ok());
    let refused = RtpPacket::new(128, 1, 160, 7, &[0]);
    assert_eq!(refused, Err(MediaError::Capacity));
}

#[test]
fn packets_differ_in_each_field() -> Result<(), MediaError> {
    let packet = RtpPacket::new(0, 1, 160, 7, &[1, 2])?;
    assert_eq!(packet, RtpPacket::new(0, 1, 160, 7, &[1, 2])?);
    for other in [
        RtpPacket::new(8, 1, 160, 7, &[1, 2])?,
        RtpPacket::new(0, 2, 160, 7, &[1, 2])?,
        RtpPacket::new(0, 1, 320, 7, &[1, 2])?,
        RtpPacket::new(0, 1, 160, 8, &[1, 2])?,
        RtpPacket::new(0, 1, 160, 7, &[1, 3])?,
        RtpPacket::new(0, 1, 160, 7, &[1])?,
        RtpPacket::new(0, 1, 160, 7, &[1, 2, 0])?,
        packet.clone().with_marker(true),
    ] {
        assert_ne!(packet, other);
    }
    Ok(())
}

#[test]
fn encryption_bounds_a_packet_before_it_reads_the_packet() -> Result<(), MediaError> {
    let session = || Srtp::new(&[7; 16], &[9; 14]);
    let payload = [0x55; MAX_PACKET - HEADER];
    let largest = RtpPacket::new(0, 1, 160, 7, &payload)?.encode()?;
    let encrypted = session()?.encrypt(&largest)?;
    assert_eq!(session()?.decrypt(&encrypted)?.as_ref(), largest.as_ref());
    let mut larger = largest.to_vec();
    larger.push(0);
    assert_eq!(session()?.encrypt(&larger), Err(MediaError::Capacity));
    larger.resize(MAX_PACKET + TAG, 0);
    let refused = session()?.decrypt(&larger);
    assert!(matches!(refused, Err(MediaError::Transport(_))));
    larger.push(0);
    assert_eq!(session()?.decrypt(&larger), Err(MediaError::Capacity));
    Ok(())
}

#[test]
fn an_element_ends_inside_its_extension() {
    for (profile, elements, fits) in [
        (0xbede, &[0x12, 1, 2, 3][..], true),
        (0xbede, &[0x13, 1, 2, 3], false),
        (0xbede, &[0x10, 1, 0x11, 1, 2, 0, 0, 0], true),
        (0xbede, &[0x10, 1, 0x12, 1], false),
        (0xbede, &[0x10, 1, 0, 0x10], false),
        (0xbede, &[0, 0, 0x10, 1], true),
        (0xbede, &[0xff, 1, 0, 0x1f], true),
        (0x1000, &[1, 2, 1, 2], true),
        (0x1000, &[1, 3, 1, 2], false),
        (0x1000, &[1, 0, 2, 0], true),
        (0x1000, &[1, 1, 9, 2, 1, 9, 0, 0], true),
        (0x1000, &[1, 1, 9, 2, 2, 9, 0, 0, 0, 0, 0, 1], false),
        (0x1000, &[0, 0, 0, 1], false),
        (0x1234, &[0x1f, 0xff, 0xff, 0xff], true),
    ] {
        let parsed = RtpPacket::parse(&extended(profile, elements));
        assert_eq!(parsed.is_ok(), fits, "{profile:x} {elements:?}");
    }
}
