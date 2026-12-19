use rusterisk_server::ControlError;
use std::path::Path;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

pub fn verify_signal(path: &Path) -> Result<(), ControlError> {
    let mut reader = rusterisk_storage::WaveReader::open(path).map_err(failure)?;
    let required = (u64::from(reader.rate()) * 80).div_ceil(1000);
    let mut consecutive = 0_u64;
    for _ in 0..1000 {
        let Some(frame) = reader.read_frame().map_err(failure)? else {
            break;
        };
        for sample in frame.samples() {
            consecutive = if (i32::from(*sample) - 4000).abs() < 300 {
                consecutive + 1
            } else {
                0
            };
            if consecutive >= required {
                return Ok(());
            }
        }
    }
    Err(ControlError::Adapter(
        "recording lacks the received signal".into(),
    ))
}
