use rusterisk_core::{CallHandle, RecordingSession};

#[test]
fn an_unconfirmed_recording_has_no_recipient() {
    let session = RecordingSession::new(CallHandle::new(41));
    assert!(session.pending());
    assert!(!session.ending());
    assert_eq!(session.finish(), None);
}
