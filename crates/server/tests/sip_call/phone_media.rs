use crate::{failure, AudioPeer};
use rusterisk_client::{CallEvent, CallId, CallSide, Client, MediaRequest};
use rusterisk_core::{DtmfDigit, DtmfTone};
use rusterisk_media::{RtpPacket, TelephoneReceiver, TelephoneSender};
use rusterisk_server::ControlError;

pub(super) async fn digits(
    client: &Client,
    id: &CallId,
    caller: &mut AudioPeer<'_>,
    peer: &crate::SocketPair,
    target: std::net::SocketAddr,
) -> Result<(), ControlError> {
    let mut stream = client.events().await.map_err(failure)?;
    assert!(matches!(
        stream.next().await.map_err(failure)?,
        Some(CallEvent::Snapshot { .. })
    ));
    let mut keypad = TelephoneSender::new(&caller.sender, 101, 8000, [3; 10]).map_err(failure)?;
    keypad
        .start(
            DtmfTone {
                digit: DtmfDigit::Five,
                duration_ms: 120,
            },
            0,
            &caller.sender,
        )
        .map_err(failure)?;
    for tick in 0..10 {
        for packet in keypad
            .poll(tick * 20, &mut caller.sender)
            .map_err(failure)?
        {
            caller
                .socket
                .data()
                .send_to(&packet.encode().map_err(failure)?, caller.target)
                .await
                .map_err(failure)?;
        }
    }
    assert_eq!(
        stream.next().await.map_err(failure)?,
        Some(CallEvent::Digit {
            id: id.clone(),
            side: CallSide::Source,
            digit: '5',
            duration_ms: 120,
        })
    );
    let digits = MediaRequest::SendDigits {
        side: CallSide::Destination,
        digits: "11".into(),
    };
    client.call_media(id, &digits).await.map_err(failure)?;
    let mut receiver = TelephoneReceiver::new(101, 8000).map_err(failure)?;
    let mut heard = String::new();
    let mut bytes = [0; 1501];
    for tick in 0..100 {
        let (size, from) = peer.data().recv_from(&mut bytes).await.map_err(failure)?;
        assert_eq!(from, target);
        let packet = RtpPacket::parse(&bytes[..size]).map_err(failure)?;
        if packet.payload_type() == 101 {
            for tone in receiver
                .push(&packet, tick * 20)
                .map_err(failure)?
                .into_tones()
            {
                assert_eq!(tone.duration_ms, 100);
                heard.push(tone.digit.symbol());
            }
            if heard.len() == 2 {
                assert_eq!(heard, "11");
                return Ok(());
            }
        }
    }
    Err(ControlError::Invalid("Missing telephone events"))
}
