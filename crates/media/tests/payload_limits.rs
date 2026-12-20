use rusterisk_core::DtmfDigit;
use rusterisk_media::{
    goodbye_reports, sender_reports, AudioDecoder, AudioFormat, MediaError, SourceReport,
    TelephoneFormat, MAX_PACKET,
};

fn sources(count: u32) -> Vec<SourceReport> {
    let source = |ssrc| SourceReport {
        ssrc,
        timestamp: 160,
        packets: 1,
        octets: 160,
    };
    (1..=count).map(source).collect()
}

#[test]
fn reports_cover_up_to_four_sources_with_a_bounded_name() {
    let longest = "n".repeat(128);
    assert!(goodbye_reports(&sources(4), 0, &longest).is_ok());
    let longer = "n".repeat(129);
    for (count, name) in [(0, "call"), (5, "call"), (1, ""), (1, &longer)] {
        let refused = sender_reports(&sources(count), 0, name);
        assert_eq!(refused, Err(MediaError::Capacity), "{count} {name}");
    }
}

#[test]
fn a_decoder_refuses_a_payload_outside_a_packet() -> Result<(), MediaError> {
    for format in [AudioFormat::Pcmu, AudioFormat::Pcma, AudioFormat::Opus] {
        let mut decoder = AudioDecoder::new(format)?;
        for length in [0, MAX_PACKET - 11] {
            let refused = decoder.push(&vec![0x55; length]);
            assert_eq!(refused, Err(MediaError::InvalidPacket), "{length}");
        }
    }
    Ok(())
}

#[test]
fn two_hundred_milliseconds_is_the_longest_companded_payload() -> Result<(), MediaError> {
    for format in [AudioFormat::Pcmu, AudioFormat::Pcma] {
        let mut decoder = AudioDecoder::new(format)?;
        for length in [1601, MAX_PACKET - 12] {
            let refused = decoder.push(&vec![0x55; length]);
            assert_eq!(refused, Err(MediaError::Capacity), "{length}");
        }
        decoder.push(&[0x55; 1600])?;
        assert_eq!(std::iter::from_fn(|| decoder.pop()).count(), 10);
    }
    Ok(())
}

#[test]
fn a_telephone_format_supports_exactly_its_negotiated_events() -> Result<(), MediaError> {
    let digits = || (0..16).filter_map(DtmfDigit::from_event);
    assert_eq!(digits().count(), 16);
    let every = TelephoneFormat::new(101, 8000)?;
    assert_eq!(every.payload_type(), 101);
    assert_eq!(every.rate(), 8000);
    assert_eq!(every.events(), u16::MAX);
    assert!(digits().all(|digit| every.supports(digit)));
    for chosen in digits() {
        let events = 1 << chosen.event();
        let format = every.with_events(events)?;
        assert_eq!(format.events(), events);
        for digit in digits() {
            assert_eq!(format.supports(digit), digit == chosen, "{digit:?}");
        }
    }
    assert_eq!(every.with_events(0), Err(MediaError::Unsupported));
    Ok(())
}
