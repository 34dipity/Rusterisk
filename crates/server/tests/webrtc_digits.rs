use rusterisk_client::{CallEvent, CallId, CallSide, CallState, Client, MediaRequest};
use rusterisk_config::{Codec, Dtmf};
use rusterisk_core::{DtmfDigit, DtmfTone};
#[path = "call_api/phones.rs"]
pub mod phones;
use rusterisk_media::MediaError;
use rusterisk_test_support::Wait;
#[path = "webrtc_leg/driver.rs"]
mod webrtc_driver;

use rusterisk_media::MAX_PACKET;
use rusterisk_server::{
    media_link::{Channels, DigitCommand},
    webrtc::{WebRtcLeg, WebRtcSession, WebRtcStats},
};
use tokio::net::UdpSocket;
#[path = "webrtc_digits/peer.rs"]
mod peer;
use peer::{failure, Clock};

struct Observed {
    before_audio: CallState,
    after_audio: CallState,
    received: Vec<(CallSide, char, u32)>,
    sent: Vec<DtmfTone>,
    duplicates: [Option<DtmfTone>; 2],
    stats: Vec<WebRtcStats>,
}

async fn send(client: &Client, id: &CallId, digits: &str) -> Result<(), MediaError> {
    client
        .call_media(
            id,
            &MediaRequest::SendDigits {
                side: CallSide::Source,
                digits: digits.into(),
            },
        )
        .await
        .map_err(failure)
}

async fn exchange(clock: Clock) -> Result<Observed, MediaError> {
    let peers = [
        UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?,
        UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?,
    ];
    let codecs: &[Codec] = match clock {
        Clock::Matching => &[Codec::Pcmu],
        Clock::Independent => &[Codec::Opus, Codec::Pcmu],
    };
    let phones = phones::Phones::start(
        &peers,
        std::net::Ipv4Addr::LOCALHOST,
        true,
        Dtmf::Rfc4733,
        codecs,
    )
    .await
    .map_err(failure)?;
    let mut applications = Vec::with_capacity(2);
    let mut jobs = Vec::with_capacity(2);
    let mut phase = "SIP admission";
    let result = Wait::Shutdown
        .bounded(async {
            let mut events = phones.client.events().await.map_err(failure)?;
            assert!(matches!(events.next().await.map_err(failure)?,Some(CallEvent::Snapshot{calls}) if calls.is_empty()));
            let stranger = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
            for peer in &peers {
                stranger.send_to(&[0x80; 12], peer.local_addr().map_err(failure)?).await.map_err(failure)?;
            }
            let id=phones.dial().await.map_err(failure)?;
            for peer in &peers {
                let session = peer::answer(peer, phones.target, clock).await?;
                let (channels, application) = peer::channels();
                jobs.push(tokio::spawn(webrtc_driver::run(session, channels)));
                applications.push(application);
            }
            loop {
                if let CallEvent::Updated{call}=events.next().await.map_err(failure)?.ok_or(MediaError::UnknownStream)? {
                    assert_eq!(call.id,id);
                    if call.state==CallState::Answered {break;}
                    assert_ne!(call.state,CallState::Connected);
                }
            }
            let [left, right] = applications.as_mut_slice() else {
                return Err(MediaError::InvalidRoute);
            };
            phase = "received RFC4733 event before audio";
            left.commands
                .try_send(DigitCommand::Tone(DtmfTone {
                    digit: DtmfDigit::Hash,
                    duration_ms: 80,
                }))
                .map_err(failure)?;
            let mut received = Vec::with_capacity(16);
            loop {
                if let CallEvent::Digit {id:call,side,digit,duration_ms} = events.next().await.map_err(failure)?.ok_or(MediaError::UnknownStream)? {
                    assert_eq!(call,id);
                    received.push((side,digit,duration_ms));
                    break;
                }
            }
            let before_audio = phones.client.call(&id).await.map_err(failure)?.state;
            phase = "known duplex audio before digit controls";
            peer::audio(left, right).await?;
            let after_audio = phones.client.call(&id).await.map_err(failure)?.state;
            phase = "Controller digit sequence delivery";
            send(&phones.client,&id, "#1D").await?;
            let mut sent = Vec::with_capacity(16);
            for _ in 0..3 {
                sent.push(left.digits.recv().await.ok_or(MediaError::UnknownStream)?);
            }
            phase = "digit completion admission reuse";
            for digit in ["0", "1", "2", "3", "4", "5", "6", "7", "8"] {
                send(&phones.client,&id, digit).await?;
                sent.push(left.digits.recv().await.ok_or(MediaError::UnknownStream)?);
            }
            phase = "known duplex audio after digit controls";
            peer::audio(left, right).await?;
            let left_duplicate = match Wait::Quiet.bounded(left.digits.recv()).await {
                Err(_) => None,
                Ok(Some(tone)) => Some(tone),
                Ok(None) => return Err(MediaError::UnknownStream),
            };
            let right_duplicate = match right.digits.try_recv() {
                Ok(tone) => Some(tone),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => None,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    return Err(MediaError::UnknownStream);
                }
            };
            phones.client.end_call(&id).await.map_err(failure)?;
            loop {
                match events.next().await.map_err(failure)?.ok_or(MediaError::UnknownStream)? {
                    CallEvent::Digit {id:call,side,digit,duration_ms} => {
                        assert_eq!(call,id);
                        if received.len()>=16{return Err(MediaError::Capacity);}
                        received.push((side,digit,duration_ms));
                    }
                    CallEvent::Updated{call} if call.id==id && call.state==CallState::Ended =>break,
                    CallEvent::Updated{..}=>{},
                    CallEvent::Incoming{..}|CallEvent::Snapshot{..}|CallEvent::RecordingFinished{..}=>return Err(MediaError::InvalidRoute),
                }
            }
            Ok::<_, MediaError>(Observed {
                before_audio,
                after_audio,
                received,
                sent,
                duplicates: [left_duplicate, right_duplicate],
                stats: Vec::with_capacity(2),
            })
        })
        .await
        .map_err(|error| failure(format!("{phase}: {error}")))
        .and_then(|result| result.map_err(|error| failure(format!("{phase}: {error}"))));
    for application in &applications {
        application.stop.send_replace(true);
    }
    let mut cleanup = Ok(());
    let mut stats = Vec::with_capacity(2);
    for job in jobs {
        match peer::finish(job).await {
            Ok(value) => stats.push(value),
            Err(error) => cleanup = peer::combine(cleanup, Err(error)),
        }
    }
    cleanup = peer::combine(cleanup, phones.stop().await.map_err(failure));
    match (result, cleanup) {
        (Ok(mut observed), Ok(())) => {
            observed.stats = stats;
            Ok(observed)
        }
        (Err(primary), Err(cleanup)) => {
            Err(failure(format!("{primary}; cleanup failed: {cleanup}")))
        }
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
    }
}

async fn verify(clock: Clock) -> Result<(), MediaError> {
    let observed = exchange(clock).await?;
    assert_eq!(observed.before_audio, CallState::Answered);
    assert_eq!(observed.after_audio, CallState::Connected);
    assert_eq!(observed.received, [(CallSide::Source, '#', 80)]);
    let expected: Vec<_> = [
        DtmfDigit::Hash,
        DtmfDigit::One,
        DtmfDigit::D,
        DtmfDigit::Zero,
        DtmfDigit::One,
        DtmfDigit::Two,
        DtmfDigit::Three,
        DtmfDigit::Four,
        DtmfDigit::Five,
        DtmfDigit::Six,
        DtmfDigit::Seven,
        DtmfDigit::Eight,
    ]
    .into_iter()
    .map(|digit| DtmfTone {
        digit,
        duration_ms: 100,
    })
    .collect();
    assert_eq!(observed.sent, expected);
    assert_eq!(observed.duplicates, [None, None]);
    assert_eq!(observed.stats.len(), 2);
    for stats in observed.stats {
        assert!(stats.transport_connected);
        assert!(stats.audio.packets_received > 0);
        assert!(stats.audio.packets_sent > 0);
    }
    Ok(())
}

#[tokio::test]
async fn controller_digits_and_received_events_cross_the_webrtc_media_hub_despite_foreign_packets(
) -> Result<(), MediaError> {
    verify(Clock::Matching).await
}

#[tokio::test]
async fn controller_digit_sequences_keep_opus_audio_and_an_independent_event_clock(
) -> Result<(), MediaError> {
    verify(Clock::Independent).await
}
