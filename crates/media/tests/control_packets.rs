use rusterisk_media::{
    inspect_rtcp, reception_report, ControlKind, MediaError, ReceptionReport, MAX_PACKET,
};

fn packet(count: u8, kind: u8, body: &[u8]) -> Vec<u8> {
    let words = u16::try_from(body.len() / 4).unwrap_or(u16::MAX);
    let mut bytes = Vec::from([0x80 | count, kind]);
    bytes.extend(words.to_be_bytes());
    bytes.extend(body);
    bytes
}

fn block(source: u32, lost: [u8; 3], sequence: u32) -> Vec<u8> {
    let mut bytes = source.to_be_bytes().to_vec();
    bytes.push(0);
    bytes.extend(lost);
    bytes.extend(sequence.to_be_bytes());
    bytes.extend([0; 12]);
    bytes
}

fn receiver(blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut body = 9_u32.to_be_bytes().to_vec();
    body.extend(blocks.concat());
    packet(blocks.len() as u8, 201, &body)
}

fn after_a_report(packet: &[u8]) -> Result<Vec<ControlKind>, MediaError> {
    inspect_rtcp(&[receiver(&[]), packet.to_vec()].concat())
}

#[test]
fn a_report_tells_what_the_peer_received() -> Result<(), MediaError> {
    for (lost, expected) in [
        ([0, 0, 5], 5),
        ([0x7f, 0xff, 0xff], 0x7f_ffff),
        ([0x80, 0, 0], -0x80_0000),
        ([0xff, 0xff, 0xff], -1),
    ] {
        let bytes = receiver(&[block(7, lost, 0x0001_0002)]);
        let report = ReceptionReport {
            reporter_ssrc: 9,
            reported_ssrc: 7,
            extended_highest_sequence: 0x0001_0002,
            cumulative_lost: expected,
        };
        assert_eq!(reception_report(&bytes, |_, _| true)?, Some(report));
    }
    Ok(())
}

#[test]
fn a_report_about_another_stream_stays_unused() -> Result<(), MediaError> {
    let bytes = receiver(&[block(7, [0; 3], 70), block(8, [0; 3], 80)]);
    for (sent, expected) in [((7, 70), Some(7)), ((8, 80), Some(8)), ((7, 80), None)] {
        let report = reception_report(&bytes, |source, sequence| (source, sequence) == sent)?;
        assert_eq!(report.map(|report| report.reported_ssrc), expected);
    }
    Ok(())
}

#[test]
fn a_compound_packet_fills_at_most_one_datagram() -> Result<(), MediaError> {
    let empty = receiver(&[]);
    let mut bytes = empty.repeat(MAX_PACKET / empty.len());
    assert_eq!(bytes.len(), MAX_PACKET);
    assert_eq!(inspect_rtcp(&bytes)?.len(), MAX_PACKET / empty.len());
    bytes.extend(&empty);
    assert_eq!(inspect_rtcp(&bytes), Err(MediaError::Capacity));
    Ok(())
}

#[test]
fn a_goodbye_reason_fills_its_words_with_zeros() {
    for (reason, accepted) in [
        (&[][..], true),
        (&[3, b'b', b'y', b'e'], true),
        (&[2, b'o', b'k', 0], true),
        (&[4, 1, 2, 3, 4, 0, 0, 0], true),
        (&[2, b'o', b'k', 1], false),
        (&[4, 1, 2, 3], false),
        (&[3, 1, 2, 3, 0, 0, 0, 0], false),
        (&[4, 1, 2, 3, 4, 0, 0, 9], false),
    ] {
        let body = [&7_u32.to_be_bytes(), reason].concat();
        let parsed = after_a_report(&packet(1, 203, &body));
        assert_eq!(parsed.is_ok(), accepted, "{reason:?}");
    }
}

#[test]
fn a_description_ends_each_source_with_zeros() {
    for (count, items, accepted) in [
        (1, &[1, 4, b'c', b'a', b'l', b'l', 0, 0][..], true),
        (1, &[1, 1, b'c', 0], true),
        (1, &[2, 5, b'n', b'a', b'm', b'e', b's', 0], true),
        (1, &[8, 2, 1, b'x', 0, 0, 0, 0], true),
        (1, &[8, 3, 1, b'x', b'y', 0, 0, 0], true),
        (1, &[1, 4, b'c', b'a', b'l', b'l', 0, 1], false),
        (1, &[1, 9, b'c', b'a', b'l', b'l', 0, 0], false),
        (1, &[8, 2, 2, b'x', 0, 0, 0, 0], false),
        (1, &[8, 0, 0, 0], false),
        (1, &[1, 1, b'c', 0, 0, 0, 0, 0], false),
        (2, &[1, 1, b'c', 0], false),
    ] {
        let body = [&7_u32.to_be_bytes(), items].concat();
        let parsed = after_a_report(&packet(count, 202, &body));
        assert_eq!(parsed.is_ok(), accepted, "{count} {items:?}");
    }
}

#[test]
fn a_packet_holds_everything_that_its_header_counts() {
    for (count, kind, length) in [
        (0, 200, 24),
        (1, 200, 48),
        (2, 200, 72),
        (0, 201, 4),
        (1, 201, 28),
        (2, 201, 52),
        (1, 203, 4),
        (2, 203, 8),
        (1, 205, 8),
        (1, 206, 8),
        (0, 207, 8),
    ] {
        let complete = after_a_report(&packet(count, kind, &vec![0; length]));
        assert!(complete.is_ok(), "{kind} {count}: {complete:?}");
        let short = after_a_report(&packet(count, kind, &vec![0; length - 4]));
        assert!(short.is_err(), "{kind} {count}: {short:?}");
    }
}
