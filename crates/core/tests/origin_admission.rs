use rusterisk_core::{OriginAction, OriginPermit, OriginRecord, OriginReservation};

#[test]
fn a_reservation_requires_the_prepared_app_and_call_id() {
    let key = ("reception", "one");
    let request = ("101", "102");
    let permit = OriginPermit::Prepared { key, request };
    for result in [OriginReservation::New, OriginReservation::Existing] {
        assert_eq!(permit.resolve(&key, &request, result), result);
        for other in [
            ("support", "one"),
            ("reception", "two"),
            ("one", "reception"),
        ] {
            assert_eq!(
                permit.resolve(&other, &request, result),
                OriginReservation::Cancelled
            );
        }
        assert_eq!(
            OriginPermit::Cancelled.resolve(&key, &request, result),
            OriginReservation::Cancelled
        );
    }
    assert_eq!(
        permit.resolve(&key, &request, OriginReservation::Cancelled),
        OriginReservation::Cancelled
    );
}

#[test]
fn a_reservation_requires_the_original_source_and_number() {
    let key = ("reception", "one");
    let permit = OriginPermit::Prepared {
        key,
        request: ("101", "102"),
    };
    for result in [OriginReservation::New, OriginReservation::Existing] {
        for changed in [("103", "102"), ("101", "103"), ("102", "101")] {
            assert_eq!(
                permit.resolve(&key, &changed, result),
                OriginReservation::Cancelled
            );
        }
    }
}

#[test]
fn a_cancelled_preparation_cannot_dial_or_replay_any_call() {
    let request = ("101", "102");
    for record in [
        OriginRecord::Missing,
        OriginRecord::Incoming,
        OriginRecord::Deferred(request),
        OriginRecord::Started {
            request,
            result: 71,
        },
    ] {
        assert_eq!(
            record.decide(request, OriginReservation::Cancelled),
            OriginAction::Conflict
        );
    }
}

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
