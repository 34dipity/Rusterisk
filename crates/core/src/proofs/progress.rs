use crate::{CallCompletion, CallMilestone, OwnedCallProgress};

fn completion() -> CallCompletion {
    match kani::any::<u8>() % 3 {
        0 => CallCompletion::Cancelled,
        1 => CallCompletion::Ended,
        _ => CallCompletion::Failed,
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn accepted_answered_and_connected_are_independent_until_completion() {
    use CallMilestone::{Accepted, Answered, MediaConnected, Ringing};
    let stages = [Accepted, Ringing, Answered, MediaConnected];
    let reached: u8 = kani::any();
    let event = stages[kani::any::<usize>() % 4];
    let probe = stages[kani::any::<usize>() % 4];
    let mut before = OwnedCallProgress::new();
    assert!(before == OwnedCallProgress::default());
    for (index, stage) in stages.into_iter().enumerate() {
        if reached & (1 << index) != 0 {
            before = before.observe(stage);
        }
    }
    for (index, stage) in stages.into_iter().enumerate() {
        assert!(before.has_reached(stage) == (reached & (1 << index) != 0));
    }
    assert!(before.completion().is_none());
    let after = before.observe(event);
    assert!(after.has_reached(probe) == (event == probe || before.has_reached(probe)));
    assert!(after.completion().is_none());
    assert!(after.observe(event) == after);
    assert!(after.observe(probe) == before.observe(probe).observe(event));

    let cause = completion();
    let ended = before.finish(cause);
    assert!(ended.completion() == Some(cause));
    assert!(ended.has_reached(probe) == before.has_reached(probe));
    assert!(ended.observe(event) == ended);
    assert!(ended.finish(completion()) == ended);
    kani::cover!(after.has_reached(Accepted) && !after.has_reached(Answered));
    kani::cover!(after.has_reached(Answered) && !after.has_reached(MediaConnected));
    kani::cover!(cause == CallCompletion::Cancelled && !ended.has_reached(Ringing));
    kani::cover!(cause == CallCompletion::Ended && ended.has_reached(MediaConnected));
    kani::cover!(cause == CallCompletion::Failed && ended.has_reached(Answered));
}
