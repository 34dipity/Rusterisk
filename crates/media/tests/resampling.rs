use rusterisk_media::{Frame, MediaError, MAX_SAMPLES};

#[test]
fn a_higher_rate_interpolates_between_samples_and_holds_the_last_one() -> Result<(), MediaError> {
    let converted = Frame::new(&[0, 100, -200], 8000)?.resample(24000)?;
    assert_eq!(converted.rate(), 24000);
    assert_eq!(
        converted.samples(),
        [0, 33, 66, 100, 0, -100, -200, -200, -200]
    );
    Ok(())
}

#[test]
fn a_lower_rate_reads_between_the_original_samples() -> Result<(), MediaError> {
    let converted = Frame::new(&[0, 10, 20, 30, 40, 50], 48000)?.resample(32000)?;
    assert_eq!(converted.samples(), [0, 15, 30, 45]);
    Ok(())
}

#[test]
fn a_ramp_keeps_its_slope_at_a_rate_without_a_whole_ratio() -> Result<(), MediaError> {
    let ramp: Vec<i16> = (0..441).map(|index| index * 10).collect();
    let converted = Frame::new(&ramp, 44100)?.resample(48000)?;
    assert_eq!(converted.samples().len(), 480);
    for (index, sample) in (0i32..).zip(converted.samples()) {
        assert_eq!(i32::from(*sample), index * 441 / 48, "{index}");
    }
    Ok(())
}

#[test]
fn a_frame_changes_its_rate_only_within_the_frame_limits() -> Result<(), MediaError> {
    let largest = Frame::new(&[7; MAX_SAMPLES / 3], 16000)?;
    assert_eq!(largest.resample(48000)?.samples(), [7; MAX_SAMPLES]);
    for samples in [MAX_SAMPLES / 3 + 1, MAX_SAMPLES] {
        let frame = Frame::new(&vec![7; samples], 16000)?;
        assert_eq!(frame.resample(48000), Err(MediaError::InvalidFrame));
    }
    let shortest = Frame::new(&[7], 48000)?;
    assert_eq!(shortest.resample(8000), Err(MediaError::InvalidFrame));
    assert_eq!(shortest.resample(48000), Ok(shortest));
    Ok(())
}
