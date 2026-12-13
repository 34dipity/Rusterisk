use crate::{DialForkError, ForwardAction, ForwardWait, Wake};

struct Request {
    required: usize,
    since: u64,
    deadline: u64,
}

impl Request {
    fn check(
        &self,
        plan: ForwardWait,
        now: u64,
        free: usize,
        retiring: usize,
        room: usize,
    ) -> Option<ForwardWait> {
        let enough = free >= self.required;
        let fits = room >= self.required;
        let pending = !enough && free as u128 + retiring as u128 >= self.required as u128;
        let wake = if pending {
            Wake::At(self.deadline)
        } else {
            Wake::Now
        };
        assert_eq!(plan.required(), self.required);
        assert_eq!(plan.wake(free, retiring), wake);
        let on_time = now < self.deadline;
        match plan.decide(now, free, retiring, room) {
            ForwardAction::Ring { since } => {
                assert!(on_time && enough && fits);
                assert_eq!(since, self.since);
                None
            }
            ForwardAction::Wait(wait) => {
                assert!(on_time && (pending || (enough && !fits)));
                assert_eq!(wait.required(), self.required);
                assert_eq!(wait.wake(0, self.required), Wake::At(self.deadline));
                Some(wait)
            }
            ForwardAction::Congestion => {
                assert!(!on_time || (!pending && !enough));
                None
            }
        }
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn forwarding_requires_slots_and_invitation_room_before_one_deadline() {
    let required = kani::any::<usize>();
    let since = kani::any::<u64>();
    let seconds = kani::any::<u16>();
    let result = ForwardWait::new(required, since, seconds);
    if required == 0 || required > 16 {
        assert!(matches!(result, Err(DialForkError::Capacity)));
        kani::cover!(required == 0);
        kani::cover!(required == usize::MAX);
        return;
    }
    let end = u128::from(since) + u128::from(seconds) * 1000;
    let Ok(deadline) = u64::try_from(end) else {
        assert!(matches!(result, Err(DialForkError::Clock)));
        kani::cover!(end == u128::from(u64::MAX) + 1);
        return;
    };
    let Ok(plan) = result else {
        assert!(false, "the ring deadline fits the clock");
        return;
    };
    let request = Request {
        required,
        since,
        deadline,
    };
    let now = since.saturating_add(kani::any());
    let available = kani::any();
    let releasing = kani::any();
    let room = kani::any();
    let waiting = request.check(plan, now, available, releasing, room);
    kani::cover!(available == 16 && required == 16 && room == 16 && now < deadline);
    kani::cover!(deadline == u64::MAX && available >= required && now == deadline);
    kani::cover!(available == 1 && required == 3 && releasing == 1 && now < deadline);
    if let Some(wait) = waiting {
        let later = now.saturating_add(kani::any());
        let free = kani::any();
        let retiring = kani::any();
        let remaining = kani::any();
        let pending = request.check(wait, later, free, retiring, remaining);
        kani::cover!(
            available == 1
                && required == 1
                && room == 0
                && free == 1
                && remaining == 1
                && later < deadline
        );
        kani::cover!(
            available == 16 && required == 16 && room == 15 && remaining == 0 && pending.is_some()
        );
        kani::cover!(
            room == 0
                && available >= required
                && free >= required
                && later == deadline
                && remaining == 0
        );
        kani::cover!(
            room == usize::MAX
                && available < required
                && free >= required
                && remaining == 0
                && pending.is_some()
        );
        kani::cover!(
            available == 0
                && releasing == 2
                && required == 1
                && free == 1
                && remaining == 1
                && later < deadline
        );
        kani::cover!(later == deadline && free == required);
        kani::cover!(required == 16 && free == 15 && retiring == 1 && pending.is_some());
        kani::cover!(free == 0 && retiring == 0 && later < deadline);
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn a_late_app_choice_cannot_replace_a_waiting_group_or_extend_its_deadline() {
    use crate::{
        DestinationAction, DestinationEvent, DestinationWait, DialFork, DialForkOutcome,
        DialForkState, DialToken,
    };

    let received: u64 = kani::any();
    let limit = kani::any::<u16>().max(1);
    let mut app = DestinationWait::new(received, limit);
    let connected: bool = kani::any();
    let started = if connected {
        received.saturating_add(u64::from(limit) * 1000)
    } else {
        received
    };
    let observed = if connected {
        started.saturating_add(kani::any())
    } else {
        started
    };
    assert!(app.queue_fallback_if_due(observed, connected));
    let resume = observed.saturating_add(kani::any());
    assert!(app.queue_fallback_if_due(resume, true));
    let Some(selected) = app.take_fallback() else {
        assert!(false, "the queued group must retain its start time");
        return;
    };
    assert!(selected == started);
    assert!(app.take_fallback().is_none());

    let phones = (kani::any::<u8>() & 15) + 1;
    let count = usize::from(phones);
    let seconds = kani::any::<u16>().max(1);
    let duration = u32::from(seconds) * 1000;
    let plan = ForwardWait::new(count, selected, seconds);
    let Some(expires) = started.checked_add(u64::from(duration)) else {
        assert!(matches!(plan, Err(DialForkError::Clock)));
        kani::cover!(connected && started == u64::MAX);
        return;
    };
    let Ok(plan) = plan else {
        assert!(false, "valid fallback must have a ring deadline");
        return;
    };
    let dispatch = plan.decide(resume, 0, count, count);
    if resume >= expires {
        assert!(matches!(dispatch, ForwardAction::Congestion));
        assert!(app.wake() == Wake::Idle);
        kani::cover!(connected && observed > started && resume == expires);
        kani::cover!(!connected && resume > expires && phones == 16);
        return;
    }
    let ForwardAction::Wait(plan) = dispatch else {
        assert!(false, "all phone slots are retiring");
        return;
    };
    assert_eq!(plan.wake(0, count), Wake::At(expires));
    let ready = resume.saturating_add(kani::any());
    assert_eq!(
        app.observe(ready, DestinationEvent::Choice),
        DestinationAction::Ignore
    );
    assert_eq!(app.wake(), Wake::Idle);
    let action = plan.decide(ready, count, 0, count);
    if ready >= expires {
        assert!(matches!(action, ForwardAction::Congestion));
        kani::cover!(ready == expires && !connected);
        return;
    }
    let ForwardAction::Ring { since } = action else {
        assert!(false, "all phones fit before the deadline");
        return;
    };
    assert_eq!(since, started);
    let token = DialToken::new(kani::any(), kani::any());
    let Ok(mut group) = DialFork::new(token, phones, since, Some(duration)) else {
        assert!(false, "the admitted group must fit the same deadline");
        return;
    };
    let all = ((1_u32 << phones) - 1) as u16;
    assert_eq!(group.wake(), Wake::At(expires));
    assert_eq!(group.state(), DialForkState::Dialing { pending: all });

    let phone = kani::any::<u8>().min(phones - 1);
    let answer = ready.saturating_add(kani::any());
    let Ok(reply) = group.answer(token, phone, answer) else {
        assert!(false, "the phone belongs to the current group");
        return;
    };
    let close = group.cancel();
    if answer < expires {
        assert_eq!(reply.outcome, DialForkOutcome::Connect { winner: phone });
        assert_eq!(close.release, 1 << phone);
        kani::cover!(connected && phones == 16 && phone == 15 && ready > started);
        kani::cover!(!connected && phones == 1 && answer == expires - 1);
        kani::cover!(expires == u64::MAX && ready == answer);
    } else {
        assert_eq!(reply.outcome, DialForkOutcome::Continue);
        assert_eq!(close.release, 0);
        kani::cover!(connected && answer == expires && ready > started);
        kani::cover!(
            connected
                && observed > started
                && resume > observed
                && ready > resume
                && answer == expires
                && phones == 16
        );
        kani::cover!(!connected && phones == 16 && answer > expires);
    }
    assert_eq!(reply.release & close.release, 0);
    assert_eq!(reply.release | close.release, all);
    assert_eq!(group.state(), DialForkState::Ended);
    assert_eq!(group.cancel().release, 0);
    assert_eq!(group.wake(), Wake::Idle);
    assert_eq!(
        app.observe(answer, DestinationEvent::Tick),
        DestinationAction::Ignore
    );
}

#[kani::proof]
#[kani::unwind(2)]
fn fallback_dispatch_keeps_the_first_due_time_and_runs_at_most_once() {
    use crate::{DestinationAction, DestinationEvent, DestinationWait};

    let start: u64 = kani::any();
    let seconds: u16 = kani::any();
    let end = u128::from(start) + u128::from(seconds) * 1000;
    let deadline = u64::try_from(end).unwrap_or(u64::MAX);
    let mut wait = DestinationWait::new(start, seconds);
    assert!(wait.take_fallback().is_none());
    assert_eq!(wait.wake(), Wake::At(deadline));

    let first = start.saturating_add(kani::any());
    let online: bool = kani::any();
    let due = wait.queue_fallback_if_due(first, online);
    assert!(due == (!online || first >= deadline));

    let retry = first.saturating_add(kani::any());
    let connected: bool = kani::any();
    let queued = wait.queue_fallback_if_due(retry, connected);
    let expected = if !online && first < deadline {
        Some(first)
    } else if retry >= deadline {
        Some(deadline)
    } else if !connected {
        Some(retry)
    } else {
        None
    };
    assert!(queued == expected.is_some());
    assert_eq!(
        wait.wake(),
        if queued {
            Wake::Now
        } else {
            Wake::At(deadline)
        }
    );

    let cancelled: bool = kani::any();
    if cancelled {
        let action = wait.observe(retry, DestinationEvent::Cancelled);
        assert!(action == DestinationAction::Ignore);
    }
    let dispatched = wait.take_fallback();
    assert!(dispatched == if cancelled { None } else { expected });
    assert!(wait.take_fallback().is_none());
    assert!(!wait.fallback_queued());
    let idle = cancelled || queued;
    assert_eq!(
        wait.wake(),
        if idle { Wake::Idle } else { Wake::At(deadline) }
    );
    let choice = wait.observe(retry, DestinationEvent::Choice);
    assert!((choice == DestinationAction::Accept) == !idle);
    assert!((choice == DestinationAction::Ignore) == idle);
    assert!(!wait.queue_fallback_if_due(u64::MAX, false));
    assert!(wait.take_fallback().is_none());

    kani::cover!(!online && first < retry && retry < deadline && connected && !cancelled);
    kani::cover!(!online && first < deadline && retry > deadline && !connected && !cancelled);
    kani::cover!(online && first < retry && retry < deadline && !connected && !cancelled);
    kani::cover!(online && first > deadline && connected && dispatched == Some(deadline));
    kani::cover!(online && first < deadline && retry == deadline && connected && !cancelled);
    kani::cover!(end > u128::from(u64::MAX) && dispatched == Some(u64::MAX));
    kani::cover!(choice == DestinationAction::Accept);
    kani::cover!(!online && first < deadline && connected && cancelled && queued);
    kani::cover!(online && !due && connected && cancelled && retry == deadline);
}
