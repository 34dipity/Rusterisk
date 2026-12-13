use rusterisk_media::{mulaw_decode, RtpPacket};
use rusterisk_server::{rtp::SocketPair, ControlError};
use rusterisk_test_support::Wait;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

pub(super) async fn receive_six_frames(
    peer: &SocketPair,
    expected: i32,
    packet_limit: usize,
) -> Result<(), ControlError> {
    Wait::Ready
        .bounded(async {
            let mut bytes = [0; 1501];
            let mut previous = None;
            let mut consecutive = 0;
            for _ in 0..packet_limit {
                let (size, _) = peer.data().recv_from(&mut bytes).await.map_err(failure)?;
                let packet = RtpPacket::parse(&bytes[..size]).map_err(failure)?;
                if packet.payload_type() == 0
                    && packet.payload().len() == 160
                    && packet
                        .payload()
                        .iter()
                        .all(|byte| (i32::from(mulaw_decode(*byte)) - expected).abs() < 300)
                {
                    let identity = (packet.ssrc(), packet.sequence(), packet.timestamp());
                    consecutive = if previous == Some(identity) {
                        consecutive + 1
                    } else {
                        1
                    };
                    previous = Some((
                        packet.ssrc(),
                        packet.sequence().wrapping_add(1),
                        packet.timestamp().wrapping_add(160),
                    ));
                    if consecutive == 6 {
                        return Ok(());
                    }
                } else {
                    previous = None;
                }
            }
            Err(ControlError::Invalid(
                "Expected consecutive received audio frames",
            ))
        })
        .await
        .map_err(failure)?
}
