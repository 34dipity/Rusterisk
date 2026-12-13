use rusterisk_media::{mulaw_decode, RtpPacket};

pub(crate) fn matches(packet: &RtpPacket, expected: &[i32; 160], tolerance: i32) -> bool {
    packet.payload_type() == 0
        && packet.payload().len() == expected.len()
        && packet
            .payload()
            .iter()
            .map(|byte| mulaw_decode(*byte))
            .zip(expected)
            .all(|(actual, expected)| (i32::from(actual) - expected).abs() < tolerance)
}
