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

// A recorder would lock its directory, and a child process of another test can briefly keep that lock.
fn wave(level: i16) -> Vec<u8> {
    const RATE: u32 = 8000;
    const SAMPLES: u32 = 3200;
    let size = SAMPLES * 2;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend([1_u16, 1].map(u16::to_le_bytes).concat());
    file.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    file.extend([2_u16, 16].map(u16::to_le_bytes).concat());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    for _ in 0..SAMPLES {
        file.extend(level.to_le_bytes());
    }
    file
}

pub(super) fn prepare_sound(directory: &std::path::Path) -> Result<(), ControlError> {
    let sounds = directory.join("sounds");
    std::fs::create_dir_all(&sounds).map_err(failure)?;
    for (name, level) in [
        ("welcome", 5000),
        ("details", -10000),
        ("closing", 11000),
        ("goodbye", -4000),
        ("reminder", 9000),
    ] {
        std::fs::write(sounds.join(format!("{name}.wav")), wave(level)).map_err(failure)?;
    }
    Ok(())
}

pub(super) async fn play(
    client: &Client,
    id: &CallId,
    source: &crate::SocketPair,
    destination: &crate::SocketPair,
) -> Result<(), ControlError> {
    crate::drain_received_audio(source)?;
    crate::drain_received_audio(destination)?;
    for sound in ["welcome", "details", "closing"] {
        request_sound(client, id, CallSide::Source, sound).await?;
    }
    request_sound(client, id, CallSide::Destination, "absent").await?;
    request_sound(client, id, CallSide::Destination, "reminder").await?;
    tokio::try_join!(hear_sound(source, 5000), hear_sound(destination, 9000))?;
    hear_sound(source, -10000).await?;
    request_sound(client, id, CallSide::Source, "goodbye").await?;
    hear_sound(source, 11000).await?;
    hear_sound(source, -4000).await
}

async fn hear_sound(socket: &crate::SocketPair, sample: i32) -> Result<(), ControlError> {
    crate::receive_six_frames(socket, sample, 150)
        .await
        .map_err(|error| failure(format!("Missing playback at level {sample} ({error})")))
}

async fn request_sound(
    client: &Client,
    id: &CallId,
    side: CallSide,
    name: &str,
) -> Result<(), ControlError> {
    let operation = MediaRequest::Play {
        side,
        sound: rusterisk_api::SoundId::try_from(name.to_owned()).map_err(failure)?,
    };
    client.call_media(id, &operation).await.map_err(failure)
}

// The sound lasts 20 frames, so six rounds of six frames need at least one repetition.
pub(super) async fn hold(
    client: &Client,
    id: &CallId,
    caller: &mut AudioPeer<'_>,
    peer: &mut AudioPeer<'_>,
) -> Result<(), ControlError> {
    let talking = (i32::from(peer.sample), i32::from(caller.sample));
    let mut stream = client.events().await.map_err(failure)?;
    assert!(matches!(
        stream.next().await.map_err(failure)?,
        Some(CallEvent::Snapshot { .. })
    ));
    for (side, heard) in [
        (CallSide::Destination, (0, 9000)),
        (CallSide::Source, (9000, 0)),
    ] {
        request_hold(client, id, side).await?;
        for _ in 0..6 {
            crate::exchange(caller, peer, heard).await?;
        }
        client
            .call_media(id, &MediaRequest::Resume { side })
            .await
            .map_err(failure)?;
        crate::exchange(caller, peer, talking).await?;
    }
    request_hold(client, id, CallSide::Destination).await?;
    crate::exchange(caller, peer, (0, 9000)).await?;
    drop(stream);
    crate::exchange(caller, peer, talking).await
}

async fn request_hold(client: &Client, id: &CallId, side: CallSide) -> Result<(), ControlError> {
    let sound = rusterisk_api::SoundId::try_from("reminder".to_owned()).map_err(failure)?;
    let operation = MediaRequest::Hold {
        side,
        sound: Some(sound),
    };
    client.call_media(id, &operation).await.map_err(failure)
}

pub(super) async fn record(
    client: &Client,
    id: &CallId,
    caller: &mut AudioPeer<'_>,
    peer: &mut AudioPeer<'_>,
    directory: &std::path::Path,
) -> Result<(), ControlError> {
    let name = rusterisk_api::ChannelId::try_from("desk-test".to_owned())?;
    client
        .call_media(id, &MediaRequest::Record { name: name.clone() })
        .await
        .map_err(failure)?;
    hold(client, id, caller, peer).await?;
    for (left, right) in [(6000, -500), (500, -8000)] {
        caller.sample = left;
        peer.sample = right;
        crate::exchange(caller, peer, (i32::from(right), i32::from(left))).await?;
    }
    let recordings = directory.join("recordings");
    let mut changes =
        rusterisk_test_support::DirectoryChanges::new(&recordings).map_err(failure)?;
    client
        .call_media(id, &MediaRequest::StopRecording { name })
        .await
        .map_err(failure)?;
    let file = recordings.join("desk-test.wav");
    while !file.try_exists().map_err(failure)? {
        changes.changed().await.map_err(failure)?;
    }
    let mut recording = rusterisk_storage::WaveReader::open(&file).map_err(failure)?;
    let mut positive = 0;
    let mut negative = 0;
    // These levels appear only after the hold.
    while let Some(frame) = recording.read_frame().map_err(failure)? {
        let near = |level: i16| {
            frame
                .samples()
                .iter()
                .all(|value| value.abs_diff(level) < 300)
        };
        if near(5500) {
            positive += 1;
        }
        if positive >= 3 && near(-7500) {
            negative += 1;
        }
    }
    assert!(
        positive >= 3 && negative >= 3,
        "Captured {positive} caller frames and {negative} peer frames"
    );
    Ok(())
}
