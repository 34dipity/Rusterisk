use super::{failure, recording, BrowserBackend};
use rusterisk_media::Frame;
use rusterisk_server::ControlError;
use rusterisk_storage::Recorder;
use std::path::{Path, PathBuf};

#[test]
fn only_the_named_finished_reference_recording_permits_download() -> Result<(), ControlError> {
    let event = |kind: &str, name: &str, state: &str| {
        serde_json::json!({
            "type":kind, "recording": {"name":name,"format":"wav","state":state}
        })
    };
    use super::driver::recording_complete;
    assert!(recording_complete(&event(
        "RecordingFinished",
        "browser-known",
        "done"
    ))?);
    assert!(!recording_complete(&event(
        "RecordingFinished",
        "another",
        "done"
    ))?);
    assert!(recording_complete(&event("RecordingFailed", "browser-known", "failed")).is_err());
    assert!(recording_complete(&event("RecordingFinished", "browser-known", "canceled")).is_err());
    Ok(())
}

async fn download(root: &Path, destination: &Path) -> Result<(), ControlError> {
    let config = super::settings("127.0.0.1:3000".parse().map_err(failure)?)?;
    let server = super::Server::bind(config, 8, root.to_owned()).await?;
    let address = server.local_addr()?;
    let controller = server.controller();
    let task = tokio::spawn(server.run());
    let operation =
        super::download_recording(BrowserBackend::Rusterisk, address, destination).await;
    controller.shutdown();
    super::combine(operation, super::joined(task).await)
}

fn saved(root: &Path, both: bool) -> Result<PathBuf, ControlError> {
    let mut writer = Recorder::create(root, "browser-known", 8000).map_err(failure)?;
    for frame in 0..10 {
        let mut samples = [0; 160];
        for (offset, sample) in samples.iter_mut().enumerate() {
            let time = (frame * 160 + offset) as f64 / 8000.0;
            let alice = (std::f64::consts::TAU * 440.0 * time).sin();
            let bob = if both {
                (std::f64::consts::TAU * 660.0 * time).sin()
            } else {
                0.0
            };
            *sample = (6000.0 * (alice + bob)) as i16;
        }
        writer
            .write(Frame::new(&samples, 8000).map_err(failure)?)
            .map_err(failure)?;
    }
    writer.finish().map_err(failure)
}

#[tokio::test]
async fn downloaded_browser_recording_matches_the_native_archive() -> Result<(), ControlError> {
    let source = tempfile::tempdir().map_err(failure)?;
    let destination = tempfile::tempdir().map_err(failure)?;
    let original = saved(source.path(), true)?;
    let expected = std::fs::read(original).map_err(failure)?;
    let downloaded = destination.path().join("browser-known.wav");
    download(source.path(), &downloaded).await?;
    recording(&downloaded)?;
    assert_eq!(std::fs::read(&downloaded).map_err(failure)?, expected);
    Ok(())
}

#[tokio::test]
async fn rejected_browser_downloads_do_not_publish_missing_or_one_sender_audio(
) -> Result<(), ControlError> {
    for missing in [false, true] {
        let source = tempfile::tempdir().map_err(failure)?;
        let destination = tempfile::tempdir().map_err(failure)?;
        if !missing {
            saved(source.path(), false)?;
        }
        let downloaded = destination.path().join("browser-known.wav");
        assert!(download(source.path(), &downloaded).await.is_err());
        assert!(!downloaded.exists());
    }
    Ok(())
}
