use super::ControlError;
use rusterisk_test_support::Wait;
use std::time::Duration;

struct PacketPosition {
    source: u32,
    sequence: u16,
    timestamp: u32,
}

impl PacketPosition {
    fn follows(&self, last: &Self) -> bool {
        let packets = self.sequence.wrapping_sub(last.sequence);
        let samples = self.timestamp.wrapping_sub(last.timestamp);
        self.source == last.source
            && matches!(packets, 1..=0x7fff)
            && samples >= u32::from(packets) * 160
            && samples < 1 << 31
    }
}

#[derive(Default)]
pub(super) struct ReceivedAudio {
    first: Option<Duration>,
    last: Duration,
    longest_gap: Duration,
    position: Option<PacketPosition>,
}

impl ReceivedAudio {
    pub(super) fn observe(
        &mut self,
        at: Duration,
        packet: &rusterisk_media::RtpPacket,
        expected: i32,
    ) -> Result<(), ControlError> {
        let current = PacketPosition {
            source: packet.ssrc(),
            sequence: packet.sequence(),
            timestamp: packet.timestamp(),
        };
        if self
            .position
            .as_ref()
            .is_none_or(|last| current.follows(last))
            && crate::pcmu::matches(packet, &[expected; 160], 300)
        {
            self.hear(at)?;
            self.position = Some(current);
        }
        Ok(())
    }

    fn hear(&mut self, at: Duration) -> Result<(), ControlError> {
        if self.first.is_some() {
            let gap = at
                .checked_sub(self.last)
                .ok_or(ControlError::Invalid("Packet clock moved backward"))?;
            self.longest_gap = self.longest_gap.max(gap);
        } else {
            self.first = Some(at);
        }
        self.last = at;
        Ok(())
    }

    pub(super) fn first_if_continuous(&self, end: Duration) -> Option<Duration> {
        let gap = self.longest_gap.max(end.checked_sub(self.last)?);
        self.first.filter(|first| {
            self.last.saturating_sub(*first) >= Duration::from_secs(1)
                && gap <= Wait::Quiet.duration()
        })
    }
}

#[test]
fn a_burst_or_an_audio_gap_cannot_validate_a_second_of_load() -> Result<(), ControlError> {
    let mut audio = ReceivedAudio::default();
    let end = Duration::from_millis(1100);
    assert_eq!(audio.first_if_continuous(end), None);
    for n in 1..=5 {
        audio.hear(Duration::from_millis(n * 20))?;
    }
    assert_eq!(audio.first_if_continuous(end), None);
    audio.hear(end)?;
    assert_eq!(audio.first_if_continuous(end), None);
    let mut audio = ReceivedAudio::default();
    for n in 1..=55 {
        audio.hear(Duration::from_millis(n * 20))?;
    }
    assert_eq!(
        audio.first_if_continuous(end),
        Some(Duration::from_millis(20))
    );
    Ok(())
}

fn sample_audio(
    headers: impl Fn(u16) -> (u16, u32, u32),
) -> Result<Option<Duration>, ControlError> {
    let mut audio = ReceivedAudio::default();
    let payload = [rusterisk_media::mulaw_encode(4000); 160];
    for n in 1..=55_u16 {
        let (sequence, timestamp, source) = headers(n);
        let packet = rusterisk_media::RtpPacket::new(0, sequence, timestamp, source, &payload)?;
        audio.observe(Duration::from_millis(u64::from(n) * 20), &packet, 4000)?;
    }
    Ok(audio.first_if_continuous(Duration::from_millis(1100)))
}

#[test]
fn a_repeated_packet_cannot_extend_the_measured_audio_interval() -> Result<(), ControlError> {
    assert_eq!(sample_audio(|_| (3, 160, 11))?, None);
    Ok(())
}

#[test]
fn backward_packet_or_shutdown_timestamps_reject_the_load_sample() -> Result<(), ControlError> {
    let mut audio = ReceivedAudio::default();
    for n in 1..=55 {
        audio.hear(Duration::from_millis(n * 20))?;
    }
    assert_eq!(audio.first_if_continuous(Duration::from_millis(1099)), None);
    assert!(audio.hear(Duration::from_millis(1050)).is_err());
    Ok(())
}

#[test]
fn fresh_audio_can_span_both_packet_counter_rollovers() -> Result<(), ControlError> {
    let first = sample_audio(|n| {
        (
            (u16::MAX - 30).wrapping_add(n),
            (u32::MAX - 3200).wrapping_add(u32::from(n) * 160),
            72,
        )
    })?;
    assert_eq!(first, Some(Duration::from_millis(20)));
    Ok(())
}

#[test]
fn only_forward_sequence_numbers_extend_a_load_sample() -> Result<(), ControlError> {
    let backward = sample_audio(|n| (u16::MAX - n, u32::from(n) * 160, 72))?;
    assert_eq!(backward, None);
    let ambiguous = sample_audio(|n| (n.wrapping_mul(1 << 15), u32::from(n) * 160, 72))?;
    assert_eq!(ambiguous, None);
    let missing = sample_audio(|n| (n * 2, u32::from(n) * 320, 72))?;
    assert_eq!(missing, Some(Duration::from_millis(20)));
    Ok(())
}

#[test]
fn two_short_streams_cannot_form_one_continuous_load_sample() -> Result<(), ControlError> {
    let first = sample_audio(|n| (n, u32::from(n) * 160, if n < 28 { 72 } else { 73 }))?;
    assert_eq!(first, None);
    Ok(())
}

#[test]
fn each_received_load_frame_must_advance_the_sample_clock() -> Result<(), ControlError> {
    for step in [0, 1, 159, 1 << 31, u32::MAX - 159] {
        let first = sample_audio(|n| (n, u32::from(n).wrapping_mul(step), 72))?;
        assert_eq!(first, None, "timestamp step {step}");
    }
    let slight_delay = sample_audio(|n| (n, u32::from(n) * 168, 72))?;
    assert_eq!(slight_delay, Some(Duration::from_millis(20)));
    Ok(())
}
