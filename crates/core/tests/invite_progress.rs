use rusterisk_core::{InviteAction, InviteInput, InviteProgress};

#[test]
fn cancellation_waits_for_a_provisional_then_starts_its_own_deadline() {
    use InviteAction::{Cancel, Wait};
    use InviteProgress::{Calling, CancelPending, Cancelling, Proceeding, Ringing};

    assert_eq!(
        Calling.update(InviteInput::Cancel, 1),
        (CancelPending, Wait)
    );
    assert_eq!(
        CancelPending.update(InviteInput::Cancel, 2),
        (CancelPending, Wait)
    );
    let sent = Cancelling { expires: 63_999 };
    for code in 100..200 {
        assert_eq!(
            CancelPending.update(InviteInput::Provisional(code), 31_999),
            (sent, Cancel)
        );
        assert_eq!(
            sent.update(InviteInput::Provisional(code), 32_001),
            (sent, Wait)
        );
    }
    for state in [Proceeding, Ringing] {
        assert_eq!(state.update(InviteInput::Cancel, 31_999), (sent, Cancel));
    }
    assert_eq!(sent.update(InviteInput::Cancel, 33_000), (sent, Wait));
    assert_eq!(
        Proceeding.update(InviteInput::Cancel, u64::MAX - 1),
        (Cancelling { expires: u64::MAX }, Cancel)
    );
    assert_eq!(
        CancelPending.update(InviteInput::Provisional(200), 6),
        (CancelPending, Wait)
    );
    for state in [Calling, Proceeding, Ringing] {
        assert!(!state.is_cancelled());
    }
    for state in [CancelPending, sent] {
        assert!(state.is_cancelled());
    }
}

#[test]
fn only_the_first_ringing_reply_reports_an_alert() {
    use InviteAction::{Ring, Wait};
    use InviteInput::Provisional;
    use InviteProgress::{Calling, Proceeding, Ringing};

    for code in 100..200 {
        let expected = if code == 180 {
            (Ringing, Ring)
        } else {
            (Proceeding, Wait)
        };
        assert_eq!(Calling.update(Provisional(code), 1), expected);
        assert_eq!(Proceeding.update(Provisional(code), 2), expected);
        assert_eq!(Ringing.update(Provisional(code), 3), (Ringing, Wait));
    }
    for code in [0, 99, 200, 487, 600, u16::MAX] {
        assert_eq!(Calling.update(Provisional(code), 4), (Calling, Wait));
    }
}
