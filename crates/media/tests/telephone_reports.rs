use rusterisk_core::DtmfDigit;
use rusterisk_media::{MediaError, RtpPacket, TelephoneEvent, TelephoneReceiver};

const SEGMENT: u32 = u16::MAX as u32;

struct Report {
    sequence: u16,
    timestamp: u32,
    digit: u8,
    ended: bool,
    duration: u16,
    marker: bool,
}

const FIRST: Report = Report {
    sequence: 1,
    timestamp: 800,
    digit: 1,
    ended: false,
    duration: 400,
    marker: true,
};

fn tones_until(expiry: u64, reports: &[(u64, Report)]) -> Result<Vec<(u8, u32)>, MediaError> {
    let mut receiver = TelephoneReceiver::new(101, 8000)?;
    let mut tones = Vec::new();
    for (now, report) in reports {
        let digit = DtmfDigit::from_event(report.digit).ok_or(MediaError::Unsupported)?;
        let payload = TelephoneEvent::new(digit, report.ended, 10, report.duration)?.encode();
        let packet = RtpPacket::new(101, report.sequence, report.timestamp, 7, &payload)?
            .with_marker(report.marker);
        tones.extend(receiver.push(&packet, *now)?.into_tones());
    }
    tones.extend(receiver.expire(expiry)?);
    let seen = tones.iter();
    Ok(seen
        .map(|tone| (tone.digit.event(), tone.duration_ms))
        .collect())
}

#[test]
fn a_repeated_packet_never_extends_the_wait_for_an_ending() -> Result<(), MediaError> {
    let earlier = Report {
        sequence: 0,
        duration: 1600,
        ..FIRST
    };
    assert_eq!(tones_until(149, &[(0, FIRST), (100, FIRST)])?, []);
    assert_eq!(tones_until(150, &[(0, FIRST), (100, FIRST)])?, [(1, 50)]);
    assert_eq!(tones_until(150, &[(0, FIRST), (100, earlier)])?, [(1, 50)]);
    Ok(())
}

#[test]
fn an_ending_may_repeat_the_last_duration_and_never_shortens_it() -> Result<(), MediaError> {
    for (expiry, duration) in [(20, 400), (150, 240)] {
        let ending = Report {
            sequence: 2,
            ended: true,
            duration,
            marker: false,
            ..FIRST
        };
        let tones = tones_until(expiry, &[(0, FIRST), (20, ending)])?;
        assert_eq!(tones, [(1, 50)], "{duration}");
    }
    Ok(())
}

#[test]
fn another_tone_starts_unless_the_report_continues_the_same_one() -> Result<(), MediaError> {
    for (offset, digit, marker, expected) in [
        (0, 2, false, &[(1, 50), (2, 50)][..]),
        (SEGMENT, 2, false, &[(1, 50), (2, 50)]),
        (SEGMENT, 1, true, &[(1, 50), (1, 50)]),
        (1600, 1, false, &[(1, 50), (1, 50)]),
        (SEGMENT, 1, false, &[(1, 8241)]),
    ] {
        let next = Report {
            sequence: 2,
            timestamp: FIRST.timestamp + offset,
            digit,
            marker,
            ..FIRST
        };
        let tones = tones_until(200, &[(0, FIRST), (20, next)])?;
        assert_eq!(tones, expected, "{offset} {digit} {marker}");
    }
    Ok(())
}
