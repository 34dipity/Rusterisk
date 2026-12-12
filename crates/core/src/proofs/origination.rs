use crate::{OriginAction, OriginRecord, OriginReservation};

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
