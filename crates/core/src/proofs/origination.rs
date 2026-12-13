use crate::{OriginAction, OriginPermit, OriginRecord, OriginReservation};

#[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
enum History {
    Unknown,
    Incoming,
    Deferred,
    Placed,
}

#[kani::proof]
#[kani::unwind(3)]
fn only_fresh_or_matching_deferred_requests_can_dial() {
    let history = kani::any::<History>();
    let fresh = kani::any::<bool>();
    let reservation = if fresh {
        OriginReservation::New
    } else {
        OriginReservation::Existing
    };
    let stored: (u64, u64) = kani::any();
    let request: (u64, u64) = kani::any();
    let result: u64 = kani::any();
    let record = match history {
        History::Unknown => OriginRecord::Missing,
        History::Incoming => OriginRecord::Incoming,
        History::Deferred => OriginRecord::Deferred(stored),
        History::Placed => OriginRecord::Started {
            request: stored,
            result,
        },
    };
    let same = request.0 == stored.0 && request.1 == stored.1;
    let may_dial = (fresh && history == History::Unknown) || (same && history == History::Deferred);
    let replay = same && history == History::Placed;
    let action = record.decide(request, reservation);
    assert!((action == OriginAction::Dial) == may_dial);
    assert!((action == OriginAction::Replay(result)) == replay);
    assert_eq!(action == OriginAction::Conflict, !may_dial && !replay);
    if action == OriginAction::Dial {
        let placed = OriginRecord::Started { request, result };
        let retry: (u64, u64) = kani::any();
        let expected = if retry == request {
            OriginAction::Replay(result)
        } else {
            OriginAction::Conflict
        };
        assert_eq!(placed.decide(retry, OriginReservation::Existing), expected);
        assert_eq!(
            OriginRecord::<_, u64>::Missing.decide(retry, OriginReservation::Existing),
            OriginAction::Conflict
        );
        kani::cover!(fresh && history == History::Unknown && retry == request);
        kani::cover!(!fresh && history == History::Deferred && retry == request);
        kani::cover!(history == History::Deferred && retry != request);
    }
    kani::cover!(!fresh && history == History::Unknown);
    kani::cover!(history == History::Incoming && fresh);
    kani::cover!(history == History::Deferred && stored.0 != request.0 && stored.1 == request.1);
    kani::cover!(history == History::Deferred && stored.0 == request.0 && stored.1 != request.1);
    kani::cover!(history == History::Placed && !fresh && same);
    kani::cover!(history == History::Placed && fresh && !same);
}

#[kani::proof]
#[kani::unwind(3)]
fn dispatch_requires_a_live_permit_for_the_same_app_call_and_request() {
    let prepared_key: (u64, u64) = kani::any();
    let prepared_request: (u64, u64) = kani::any();
    let key: (u64, u64) = kani::any();
    let request: (u64, u64) = kani::any();
    let recorded: (u64, u64) = kani::any();
    let result: u64 = kani::any();
    let cancelled: bool = kani::any();
    let fresh: bool = kani::any();
    let receipt = if fresh {
        OriginReservation::New
    } else {
        OriginReservation::Existing
    };
    let mut permit = OriginPermit::Prepared {
        key: prepared_key,
        request: prepared_request,
    };
    assert!(permit.resolve(&prepared_key, &prepared_request, receipt) == receipt);
    if cancelled {
        permit = OriginPermit::Cancelled;
    }
    let reservation = permit.resolve(&key, &request, receipt);
    let app = key.0 == prepared_key.0;
    let id = key.1 == prepared_key.1;
    let source = request.0 == prepared_request.0;
    let number = request.1 == prepared_request.1;
    let same = app && id && source && number;
    let allowed = same && !cancelled;
    assert!((reservation == receipt) == allowed);
    assert!((reservation == OriginReservation::Cancelled) == !allowed);
    assert!(permit.resolve(&prepared_key, &prepared_request, reservation) == reservation);

    let history: History = kani::any();
    let record = match history {
        History::Unknown => OriginRecord::Missing,
        History::Incoming => OriginRecord::Incoming,
        History::Deferred => OriginRecord::Deferred(recorded),
        History::Placed => OriginRecord::Started {
            request: recorded,
            result,
        },
    };
    let action = record.decide(request, reservation);
    let matching = recorded.0 == request.0 && recorded.1 == request.1;
    let first = history == History::Unknown && fresh;
    let retry = history == History::Deferred && matching;
    let dial = allowed && (first || retry);
    let replay = allowed && history == History::Placed && matching;
    assert!((action == OriginAction::Dial) == dial);
    assert!((action == OriginAction::Replay(result)) == replay);
    assert!((action == OriginAction::Conflict) == (!dial && !replay));

    kani::cover!(first && !cancelled && !app && id && source && number);
    kani::cover!(first && !cancelled && app && !id && source && number);
    kani::cover!(first && !cancelled && app && id && !source && number);
    kani::cover!(first && !cancelled && app && id && source && !number);
    kani::cover!(first && dial);
    kani::cover!(allowed && history == History::Unknown && !fresh);
    kani::cover!(retry && dial && !fresh);
    kani::cover!(allowed && history == History::Deferred && !matching);
    kani::cover!(replay && !fresh);
    kani::cover!(allowed && history == History::Placed && !matching);
    kani::cover!(allowed && history == History::Incoming);
    kani::cover!(same && cancelled && first);
    kani::cover!(same && cancelled && retry && !fresh);
    kani::cover!(same && cancelled && history == History::Placed && matching);
    kani::cover!(!cancelled && !app && id && source && number && retry && !fresh);
    kani::cover!(
        !cancelled && app && !id && source && number && history == History::Placed && matching
    );
}

#[kani::proof]
#[kani::unwind(2)]
fn reordered_reservations_cannot_place_the_same_call_twice() {
    use OriginAction::{Conflict, Dial, Replay};
    use OriginReservation::{Existing, New};

    let key: (u64, u64) = kani::any();
    let request: (u64, u64) = kani::any();
    let retry: (u64, u64) = kani::any();
    let snapshot: u64 = kani::any();
    let first_is_new: bool = kani::any();
    let cancelled_before_first: bool = kani::any();
    let cancelled_between_replies: bool = kani::any();
    let has_capacity: bool = kani::any();
    let evicted: bool = kani::any();

    let (first, second) = if first_is_new {
        (New, Existing)
    } else {
        (Existing, New)
    };
    let mut permit = if cancelled_before_first {
        OriginPermit::Cancelled
    } else {
        OriginPermit::Prepared { key, request }
    };
    let first_receipt = permit.resolve(&key, &request, first);
    let action = OriginRecord::<_, u64>::Missing.decide(request, first_receipt);
    let may_attempt_first = first_is_new && !cancelled_before_first;
    assert!(action == if may_attempt_first { Dial } else { Conflict });

    let started = action == Dial && has_capacity;
    let deferred = action == Dial && !has_capacity;
    let record = if started && !evicted {
        OriginRecord::Started {
            request,
            result: snapshot,
        }
    } else if deferred && !evicted && !cancelled_between_replies {
        OriginRecord::Deferred(request)
    } else {
        OriginRecord::Missing
    };
    if cancelled_between_replies {
        permit = OriginPermit::Cancelled;
    }
    let second_receipt = permit.resolve(&key, &retry, second);
    let result = record.decide(retry, second_receipt);
    let same = request.0 == retry.0 && request.1 == retry.1;
    let uninterrupted = !cancelled_before_first && !cancelled_between_replies;
    let live = uninterrupted && same;
    let dial = live && (!first_is_new || (!has_capacity && !evicted));
    let replay = live && first_is_new && has_capacity && !evicted;
    assert!((result == Dial) == dial);
    assert!((result == Replay(snapshot)) == replay);
    assert!((result == Conflict) == (!dial && !replay));
    assert!(!(started && result == Dial));
    assert!(OriginRecord::<_, u64>::Missing.decide(retry, Existing) == Conflict);

    let early_hangup = same && cancelled_before_first && !cancelled_between_replies;
    let later_hangup = same && !cancelled_before_first && cancelled_between_replies;
    kani::cover!(started && result == Replay(snapshot));
    kani::cover!(started && live && evicted && result == Conflict);
    kani::cover!(started && later_hangup && !evicted && result == Conflict);
    kani::cover!(deferred && result == Dial);
    kani::cover!(deferred && live && evicted && result == Conflict);
    kani::cover!(deferred && later_hangup && !evicted && result == Conflict);
    kani::cover!(!first_is_new && action == Conflict && result == Dial);
    kani::cover!(!first_is_new && later_hangup && result == Conflict);
    kani::cover!(first_is_new && early_hangup && result == Conflict);
    kani::cover!(!first_is_new && early_hangup && result == Conflict);
    kani::cover!(!first_is_new && uninterrupted && request.0 != retry.0 && request.1 == retry.1);
    kani::cover!(!first_is_new && uninterrupted && request.0 == retry.0 && request.1 != retry.1);
}
