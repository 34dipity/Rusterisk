use rusterisk_core::{OriginAction, OriginRecord, OriginReservation};

#[test]
fn an_unknown_id_requires_a_fresh_reservation() {
    let request = ("101", "102");
    let absent = || OriginRecord::<_, u8>::Missing;
    assert_eq!(
        absent().decide(request, OriginReservation::New),
        OriginAction::Dial
    );
    assert_eq!(
        absent().decide(request, OriginReservation::Existing),
        OriginAction::Conflict
    );
}

#[test]
fn only_the_reserved_numbers_can_retry_after_a_refusal() {
    for reservation in [OriginReservation::New, OriginReservation::Existing] {
        let pending = || OriginRecord::<_, u8>::Deferred(("101", "102"));
        assert_eq!(
            pending().decide(("101", "102"), reservation),
            OriginAction::Dial
        );
        for changed in [("100", "102"), ("101", "103"), ("102", "101")] {
            assert_eq!(
                pending().decide(changed, reservation),
                OriginAction::Conflict
            );
        }
    }
}

#[test]
fn a_call_that_already_started_can_only_return_its_existing_result() {
    for reservation in [OriginReservation::New, OriginReservation::Existing] {
        let current = || OriginRecord::Started {
            request: ("101", "102"),
            result: 71,
        };
        assert_eq!(
            current().decide(("101", "102"), reservation),
            OriginAction::Replay(71)
        );
        for changed in [("100", "102"), ("101", "103")] {
            assert_eq!(
                current().decide(changed, reservation),
                OriginAction::Conflict
            );
        }
        assert_eq!(
            OriginRecord::<_, u8>::Incoming.decide(("101", "102"), reservation),
            OriginAction::Conflict
        );
    }
}
