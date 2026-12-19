//! Runs apart from `process_recovery`, where storage locks failed while other tests started servers.

use rusterisk_media::Frame;
use rusterisk_server::ControlError;

#[path = "process_recovery/recorded_signal.rs"]
mod recorded_signal;
use recorded_signal::verify_signal;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

#[test]
fn recovery_audio_oracle_rejects_silence_wrong_audio_and_short_transients(
) -> Result<(), ControlError> {
    let root = tempfile::tempdir().map_err(failure)?;
    for (index, (rate, sample, frames, accepted)) in [
        (8000, 0, 4, false),
        (8000, -7000, 4, false),
        (8000, 4000, 3, false),
        (8000, 4000, 4, true),
        (16000, 4000, 4, false),
        (16000, 4000, 8, true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut recorder =
            rusterisk_storage::Recorder::create(root.path(), &format!("oracle-{index}"), rate)
                .map_err(failure)?;
        for _ in 0..frames {
            recorder
                .write(Frame::new(&[sample; 160], rate).map_err(failure)?)
                .map_err(failure)?;
        }
        let file = recorder.finish().map_err(failure)?;
        assert_eq!(verify_signal(&file).is_ok(), accepted);
    }
    Ok(())
}
