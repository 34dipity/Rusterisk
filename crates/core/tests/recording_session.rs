use rusterisk_core::{CallHandle, RecordingSession};

#[test]
fn an_unconfirmed_recording_has_no_recipient() {
    let session = RecordingSession::new(CallHandle::new(41));
    assert!(session.pending());
    assert!(!session.ending());
    assert_eq!(session.finish(), None);
}

#[test]
fn the_admission_acknowledgement_names_the_initial_call_generation() {
    for generation in [1, 64, u64::MAX] {
        let recipient = CallHandle::new(generation);
        let mut session = RecordingSession::new(recipient);
        session.admit();
        session.admit();
        assert!(!session.pending());
        assert!(!session.ending());
        assert_eq!(session.finish(), Some(recipient));
    }
}
