use rusterisk_media::{AudioTarget, Frame, MediaError, Mixer};

fn mixer(members: u8) -> Result<Mixer<u8>, MediaError> {
    let mut mixer = Mixer::new(4);
    for key in 1..=members {
        mixer.insert(key)?;
    }
    Ok(mixer)
}

#[test]
fn a_member_reports_the_bridge_that_it_joined() -> Result<(), MediaError> {
    let mut mixer = mixer(3)?;
    mixer.bridge(7, &[1, 2])?;
    assert_eq!(
        [1, 2, 3, 9].map(|key| mixer.bridge_for(&key)),
        [Some(7), Some(7), None, None]
    );
    mixer.bridge(7, &[2])?;
    assert_eq!(mixer.bridge_for(&1), None);
    Ok(())
}

#[test]
fn a_bridge_refuses_a_repeated_member_and_too_many_members() -> Result<(), MediaError> {
    let mut mixer = mixer(4)?;
    for (members, refused) in [
        (&[1, 1][..], MediaError::InvalidRoute),
        (&[1, 2, 3, 4, 5], MediaError::InvalidRoute),
        (&[1, 5], MediaError::UnknownStream),
    ] {
        assert_eq!(mixer.bridge(7, members), Err(refused), "{members:?}");
        assert_eq!(mixer.bridge_for(&1), None);
    }
    mixer.bridge(7, &[1, 2, 3, 4])
}

#[test]
fn playback_needs_a_known_channel_and_a_whole_frame_at_the_mixing_rate() -> Result<(), MediaError> {
    let mut mixer = mixer(1)?;
    let whole = Frame::new(&[9; 960], 48000)?;
    let short = Frame::new(&[9; 959], 48000)?;
    let slow = Frame::new(&[9; 960], 44100)?;
    for (target, frame, refused) in [
        (AudioTarget::Channel(2), whole, MediaError::UnknownStream),
        (AudioTarget::Channel(1), short, MediaError::InvalidFrame),
        (AudioTarget::Channel(1), slow, MediaError::InvalidFrame),
        (AudioTarget::Bridge(7), short, MediaError::InvalidFrame),
    ] {
        let mixed = mixer.tick_with_playback(&[(target.clone(), frame)]);
        assert_eq!(mixed.err(), Some(refused), "{target:?}");
    }
    let mixed = mixer.tick_with_playback(&[(AudioTarget::Channel(1), whole)])?;
    assert_eq!(mixed.channels, [(1, whole)]);
    Ok(())
}
