use super::{RecordingEnd, RecordingTarget, Recordings};
use crate::storage::{StorageWorker, WorkerError};
use rusterisk_api::ChannelId;
use rusterisk_core::{MediaTaskKind, MediaTasks, RecordingControl};
use rusterisk_media::{Frame, MediaError};
use rusterisk_storage::WaveReader;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::Instant;

fn failure(error: impl std::fmt::Display) -> MediaError {
    MediaError::Transport(error.to_string())
}

#[tokio::test]
async fn recording_prompts_exclude_early_input_and_release_their_completion_receiver_on_cancel(
) -> Result<(), MediaError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let key = crate::CallKey {
        id: ChannelId::try_from("phone".to_owned()).map_err(failure)?,
        generation: 1,
    };
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    for name in ["completed", "failed", "canceled"] {
        let token = tasks
            .reserve(MediaTaskKind::Recording)
            .map_err(|_| MediaError::Capacity)?;
        let (completed, completion) = oneshot::channel();
        recordings.reserve(token, RecordingTarget::Channel(key.clone()), completed)?;
        let sink = storage
            .record(ChannelId::try_from(name.to_owned()).map_err(failure)?, 8000)
            .await
            .map_err(failure)?;
        let (prompt, receiver) = oneshot::channel();
        let start = Instant::now();
        let options = rusterisk_api::RecordingOptions {
            beep: true,
            max_duration_seconds: rusterisk_api::RecordingSeconds::try_from(1).map_err(failure)?,
            ..Default::default()
        };
        recordings.attach_options_at(token, sink, options, Some(receiver), start)?;
        recordings.channel(&key, &Frame::new(&[8000; 160], 8000)?);
        recordings.bridges_at(&[], start + Duration::from_secs(10))?;
        assert_eq!(recordings.captures.len(), 1);
        if name == "canceled" {
            recordings.end(token, RecordingEnd::Cancel);
            assert!(prompt.is_closed());
        } else if name == "failed" {
            prompt
                .send(Err(MediaError::InvalidFrame))
                .map_err(|_| MediaError::InvalidRoute)?;
            recordings.bridges_at(&[], start + Duration::from_secs(10))?;
        } else {
            recordings.control_at(
                token,
                RecordingControl::Pause,
                start + Duration::from_secs(10),
            )?;
            prompt.send(Ok(())).map_err(|_| MediaError::InvalidRoute)?;
            recordings.bridges_at(&[], start + Duration::from_secs(10))?;
            recordings.channel(&key, &Frame::new(&[9000; 160], 8000)?);
            recordings.control_at(
                token,
                RecordingControl::Resume,
                start + Duration::from_secs(10),
            )?;
            recordings.channel(&key, &Frame::new(&[1234; 160], 8000)?);
            recordings.end(token, RecordingEnd::Finish);
        }
        while let Some(result) = recordings.workers.join_next().await {
            result.map_err(failure)?;
        }
        completion.await.map_err(failure)?.map_err(failure)?;
        let path = directory.path().join(format!("recordings/{name}.wav"));
        if name == "completed" {
            let mut reader = WaveReader::open(&path).map_err(failure)?;
            assert_eq!(
                reader
                    .read_frame()
                    .map_err(failure)?
                    .ok_or(MediaError::InvalidFrame)?
                    .samples(),
                [1234; 160]
            );
            assert!(reader.read_frame().map_err(failure)?.is_none());
        } else {
            assert!(!path.exists());
        }
        assert!(tasks.finish(token));
    }
    worker.close().await.map_err(failure)?;
    Ok(())
}

#[tokio::test]
async fn silence_limits_detect_original_input_and_keep_only_two_hundred_milliseconds_of_the_tail(
) -> Result<(), MediaError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let key = crate::CallKey {
        id: ChannelId::try_from("phone".to_owned()).map_err(failure)?,
        generation: 1,
    };
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    for (name, muted, prefix, pause_at) in [
        ("quiet", false, 0, None),
        ("muted", true, 0, None),
        ("split", false, 3, None),
        ("paused", false, 0, Some(5)),
        ("midway", false, 0, Some(25)),
    ] {
        let token = tasks
            .reserve(MediaTaskKind::Recording)
            .map_err(|_| MediaError::Capacity)?;
        let (completed, completion) = oneshot::channel();
        recordings.reserve(token, RecordingTarget::Channel(key.clone()), completed)?;
        let sink = storage
            .record(ChannelId::try_from(name.to_owned()).map_err(failure)?, 8000)
            .await
            .map_err(failure)?;
        recordings.attach(
            token,
            sink,
            rusterisk_api::RecordingOptions {
                max_silence_seconds: rusterisk_api::RecordingSeconds::try_from(1)
                    .map_err(failure)?,
                ..Default::default()
            },
            None,
        )?;
        if muted {
            recordings.control(token, RecordingControl::Mute)?;
        }
        for index in 0..if muted { 60 } else { 56 } {
            if pause_at == Some(index) {
                recordings.control(token, RecordingControl::Pause)?;
            }
            let sample = if muted || index < 5 { 128 } else { 127 };
            let samples = [sample; 160];
            if prefix != 0 {
                recordings.channel(&key, &Frame::new(&samples[..prefix], 8000)?);
                storage.recordings().await.map_err(failure)?;
            }
            recordings.channel(&key, &Frame::new(&samples[prefix..], 8000)?);
            storage.recordings().await.map_err(failure)?;
        }
        if muted {
            assert_eq!(recordings.captures.len(), 1);
            recordings.end(token, RecordingEnd::Finish);
        } else {
            assert!(recordings.captures.is_empty());
        }
        while let Some(result) = recordings.workers.join_next().await {
            result.map_err(failure)?;
        }
        completion.await.map_err(failure)?.map_err(failure)?;
        let mut reader = WaveReader::open(&directory.path().join(format!("recordings/{name}.wav")))
            .map_err(failure)?;
        let expected = if muted {
            60
        } else {
            pause_at.unwrap_or(15).min(15)
        };
        for index in 0..expected {
            let sample = if muted {
                0
            } else if index < 5 {
                128
            } else {
                127
            };
            assert_eq!(
                reader
                    .read_frame()
                    .map_err(failure)?
                    .ok_or(MediaError::InvalidFrame)?
                    .samples(),
                [sample; 160]
            );
        }
        assert!(reader.read_frame().map_err(failure)?.is_none());
        assert!(tasks.finish(token));
    }
    worker.close().await.map_err(failure)?;
    Ok(())
}

#[tokio::test]
async fn stop_keys_finish_only_matching_channel_generations_and_bridge_members(
) -> Result<(), MediaError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let key = crate::CallKey {
        id: ChannelId::try_from("phone".to_owned()).map_err(failure)?,
        generation: 1,
    };
    let mut recordings = Recordings::new();
    let mut completions = Vec::new();
    for (generation, target, name, stop_key) in [
        (
            1,
            RecordingTarget::Channel(key.clone()),
            "channel",
            rusterisk_api::RecordingTermination::Hash,
        ),
        (
            2,
            RecordingTarget::Bridge(2),
            "bridge",
            rusterisk_api::RecordingTermination::Any,
        ),
    ] {
        let mut tasks = MediaTasks::new(generation);
        let token = tasks
            .reserve(MediaTaskKind::Recording)
            .map_err(|_| MediaError::Capacity)?;
        let (completed, completion) = oneshot::channel();
        recordings.reserve(token, target, completed)?;
        let sink = storage
            .record(ChannelId::try_from(name.to_owned()).map_err(failure)?, 8000)
            .await
            .map_err(failure)?;
        recordings.attach(
            token,
            sink,
            rusterisk_api::RecordingOptions {
                terminate_on: stop_key,
                ..Default::default()
            },
            None,
        )?;
        recordings.control(token, RecordingControl::Pause)?;
        completions.push(completion);
    }
    recordings.received_digit(
        &crate::CallKey {
            generation: 3,
            ..key.clone()
        },
        None,
        rusterisk_core::DtmfDigit::Hash,
    );
    recordings.received_digit(&key, Some(3), rusterisk_core::DtmfDigit::One);
    assert_eq!(recordings.captures.len(), 2);
    recordings.received_digit(&key, Some(2), rusterisk_core::DtmfDigit::One);
    assert_eq!(recordings.captures.len(), 1);
    recordings.received_digit(&key, None, rusterisk_core::DtmfDigit::Hash);
    assert!(recordings.captures.is_empty());
    while let Some(result) = recordings.workers.join_next().await {
        result.map_err(failure)?;
    }
    for completed in completions {
        completed.await.map_err(failure)?.map_err(failure)?;
    }
    assert_eq!(storage.recordings().await.map_err(failure)?.len(), 2);
    worker.close().await.map_err(failure)?;
    Ok(())
}

#[tokio::test]
async fn duration_limits_start_after_file_attachment_and_ignore_paused_time(
) -> Result<(), MediaError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    let token = tasks
        .reserve(MediaTaskKind::Recording)
        .map_err(|_| MediaError::Capacity)?;
    let (completed, mut completion) = oneshot::channel();
    recordings.reserve(token, RecordingTarget::Bridge(1), completed)?;
    let sink = storage
        .record(
            ChannelId::try_from("limited".to_owned()).map_err(failure)?,
            8000,
        )
        .await
        .map_err(failure)?;
    let start = Instant::now();
    let options = rusterisk_api::RecordingOptions {
        max_duration_seconds: rusterisk_api::RecordingSeconds::try_from(1).map_err(failure)?,
        ..Default::default()
    };
    recordings.attach_options_at(token, sink, options, None, start)?;
    recordings.bridges_at(&[], start + Duration::from_millis(1999))?;
    recordings.control_at(
        token,
        RecordingControl::Pause,
        start + Duration::from_millis(1999),
    )?;
    recordings.bridges_at(&[], start + Duration::from_secs(10))?;
    assert!(matches!(
        completion.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    recordings.control_at(
        token,
        RecordingControl::Resume,
        start + Duration::from_secs(10),
    )?;
    recordings.bridges_at(&[], start + Duration::from_millis(10001))?;
    while let Some(result) = recordings.workers.join_next().await {
        result.map_err(failure)?;
    }
    completion.await.map_err(failure)?.map_err(failure)?;
    assert!(recordings.captures.is_empty());
    assert!(directory.path().join("recordings/limited.wav").exists());
    worker.close().await.map_err(failure)?;
    Ok(())
}

#[tokio::test]
async fn paused_audio_is_absent_and_input_settings_survive_resumption() -> Result<(), MediaError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    let token = tasks
        .reserve(MediaTaskKind::Recording)
        .map_err(|_| MediaError::Capacity)?;
    let (completed, completion) = oneshot::channel();
    recordings.reserve(token, RecordingTarget::Bridge(1), completed)?;
    assert_eq!(
        recordings.control(token, RecordingControl::Pause),
        Err(MediaError::InvalidRoute)
    );
    let name = ChannelId::try_from("controlled".to_owned()).map_err(failure)?;
    recordings.attach(
        token,
        storage.record(name, 8000).await.map_err(failure)?,
        Default::default(),
        None,
    )?;
    recordings.bridges(&[(1, Frame::new(&[1000; 960], 48000)?)])?;
    storage.recordings().await.map_err(failure)?;
    recordings.control(token, RecordingControl::Pause)?;
    recordings.control(token, RecordingControl::Mute)?;
    recordings.bridges(&[(1, Frame::new(&[9000; 960], 48000)?)])?;
    recordings.control(token, RecordingControl::Resume)?;
    recordings.bridges(&[(1, Frame::new(&[8000; 960], 48000)?)])?;
    storage.recordings().await.map_err(failure)?;
    recordings.control(token, RecordingControl::Unmute)?;
    recordings.bridges(&[(1, Frame::new(&[2000; 960], 48000)?)])?;
    recordings.end(token, RecordingEnd::Finish);
    while let Some(result) = recordings.workers.join_next().await {
        result.map_err(failure)?;
    }
    completion.await.map_err(failure)?.map_err(failure)?;
    let mut reader =
        WaveReader::open(&directory.path().join("recordings/controlled.wav")).map_err(failure)?;
    for expected in [1000, 0, 2000] {
        let frame = reader
            .read_frame()
            .map_err(failure)?
            .ok_or(MediaError::UnknownStream)?;
        assert_eq!(frame.samples(), [expected; 160]);
    }
    assert!(reader.read_frame().map_err(failure)?.is_none());
    worker.close().await.map_err(failure)?;
    Ok(())
}

// A bridge recording that waits for its file ends after five seconds of runtime time.
#[tokio::test(start_paused = true)]
async fn a_waiting_recording_ends_after_five_seconds_of_runtime_time() -> Result<(), MediaError> {
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    let token = tasks
        .reserve(MediaTaskKind::Recording)
        .map_err(|_| MediaError::Capacity)?;
    let (completed, mut completion) = oneshot::channel();
    recordings.reserve(token, RecordingTarget::Bridge(1), completed)?;
    tokio::time::advance(Duration::from_secs(5)).await;
    recordings.bridges(&[])?;
    assert!(matches!(
        completion.try_recv().map_err(failure)?,
        Err(WorkerError::Timeout)
    ));
    Ok(())
}

#[test]
fn waiting_recordings_expire_at_their_deadline_and_release_their_target() -> Result<(), MediaError>
{
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    let token = tasks
        .reserve(MediaTaskKind::Recording)
        .map_err(|_| MediaError::Capacity)?;
    let (completed, mut completion) = oneshot::channel();
    recordings.reserve(token, RecordingTarget::Bridge(1), completed)?;
    let deadline = recordings
        .captures
        .get(&token)
        .ok_or(MediaError::UnknownStream)?
        .requested
        + Duration::from_secs(5);
    recordings.bridges_at(&[], deadline - Duration::from_millis(1))?;
    assert!(matches!(
        completion.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    recordings.bridges_at(&[], deadline)?;
    assert!(matches!(
        completion.try_recv().map_err(failure)?,
        Err(WorkerError::Timeout)
    ));
    assert!(tasks.finish(token));
    let replacement = tasks
        .reserve(MediaTaskKind::Recording)
        .map_err(|_| MediaError::Capacity)?;
    let (completed, _completion) = oneshot::channel();
    recordings.reserve(replacement, RecordingTarget::Bridge(1), completed)?;
    Ok(())
}

#[tokio::test]
async fn recording_attachment_checks_expiry_before_the_next_audio_tick() -> Result<(), MediaError> {
    let directory = tempfile::tempdir().map_err(failure)?;
    let (storage, worker) = StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(failure)?;
    let mut recordings = Recordings::new();
    let mut tasks = MediaTasks::new(1);
    let token = tasks
        .reserve(MediaTaskKind::Recording)
        .map_err(|_| MediaError::Capacity)?;
    let (completed, mut completion) = oneshot::channel();
    recordings.reserve(token, RecordingTarget::Bridge(1), completed)?;
    let deadline = recordings
        .captures
        .get(&token)
        .ok_or(MediaError::UnknownStream)?
        .requested
        + Duration::from_secs(5);
    let name = ChannelId::try_from("expired".to_owned()).map_err(failure)?;
    let sink = storage.record(name.clone(), 8000).await.map_err(failure)?;
    assert!(matches!(
        recordings.attach_options_at(token, sink, Default::default(), None, deadline),
        Err(MediaError::Transport(_))
    ));
    assert!(matches!(
        completion.try_recv().map_err(failure)?,
        Err(WorkerError::Timeout)
    ));
    let replacement = storage.record(name, 8000).await.map_err(failure)?;
    replacement.cancel().await.map_err(failure)?;
    worker.close().await.map_err(failure)?;
    Ok(())
}
