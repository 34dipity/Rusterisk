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

#[test]
fn storage_can_refuse_only_before_its_first_acknowledgement() {
    for cancelled in [false, true] {
        let mut session = RecordingSession::new(CallHandle::new(7));
        assert!(session.accepts_refusal());
        if cancelled {
            assert!(session.end(RecordingEnd::Cancel));
            assert!(session.accepts_refusal());
        }
        session.admit();
        assert!(!session.accepts_refusal());
        assert_eq!(session.ending(), cancelled);
        assert_eq!(session.end(RecordingEnd::Finish), !cancelled);
        assert!(!session.accepts_refusal());
        assert_eq!(session.finish(), (!cancelled).then_some(CallHandle::new(7)));
    }
}
