use rusterisk_core::{CallHandle, RecordingEnd, RecordingSession};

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

#[test]
fn cancelling_before_admission_excludes_every_later_result() {
    let mut session = RecordingSession::new(CallHandle::new(1));
    assert!(!session.end(RecordingEnd::Finish));
    assert!(session.pending());
    assert!(!session.ending());
    assert!(session.end(RecordingEnd::Cancel));
    session.admit();
    assert!(!session.pending());
    assert!(session.ending());
    assert!(!session.end(RecordingEnd::Cancel));
    assert!(!session.end(RecordingEnd::Finish));
    assert_eq!(session.finish(), None);
}

#[test]
fn only_the_first_stop_decides_whether_storage_reports_to_the_app() {
    for first in [RecordingEnd::Finish, RecordingEnd::Cancel] {
        let recipient = CallHandle::new(u64::MAX);
        let mut session = RecordingSession::new(recipient);
        session.admit();
        assert!(session.end(first));
        assert!(!session.pending());
        assert!(session.ending());
        session.admit();
        assert!(!session.end(RecordingEnd::Cancel));
        assert!(!session.end(RecordingEnd::Finish));
        assert_eq!(
            session.finish(),
            (first == RecordingEnd::Finish).then_some(recipient)
        );
    }
}
