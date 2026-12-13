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
    let read = wait.fallback_time(first, online);
    let first_due = if first >= deadline {
        Some(deadline)
    } else if online {
        None
    } else {
        Some(first)
    };
    assert!(read == first_due);
    assert!(!wait.fallback_queued());
    assert!(wait.wake() == Wake::At(deadline));
    let due = wait.queue_fallback_if_due(first, online);
    assert!(due == (!online || first >= deadline));

    let retry = first.saturating_add(kani::any());
    let connected: bool = kani::any();
    let reread = wait.fallback_time(retry, connected);
    assert!(wait.fallback_queued() == due);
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
    assert!(reread == expected);
    assert!(queued == expected.is_some());
    if queued {
        assert!(wait.fallback_time(u64::MAX, kani::any()) == reread);
    }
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
    if cancelled || queued {
        assert!(wait.fallback_time(u64::MAX, false).is_none());
    }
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
    kani::cover!(online && first < deadline && read.is_none() && retry > deadline && connected);
    kani::cover!(online && first == deadline && read == Some(first) && !cancelled);
    kani::cover!(!online && first < deadline && retry > deadline && connected && reread == read);
    kani::cover!(read.is_some() && reread.is_some() && cancelled && dispatched.is_none());
}

#[kani::proof]
#[kani::unwind(2)]
fn a_closed_stream_wakes_all_pending_offers_without_repeating_dispatch() {
    use crate::DestinationWait;

    let a: u64 = kani::any();
    let b = a.saturating_add(kani::any());
    let now = b.saturating_add(kani::any());
    let first_limit: u16 = kani::any();
    let second_limit: u16 = kani::any();
    let first_end = a.saturating_add(u64::from(first_limit) * 1000);
    let second_end = b.saturating_add(u64::from(second_limit) * 1000);
    let mut first = DestinationWait::new(a, first_limit);
    let mut second = DestinationWait::new(b, second_limit);
    let first_due = now >= first_end;
    let second_due = now >= second_end;
    assert!(first.queue_fallback_if_due(now, true) == first_due);
    assert!(second.queue_fallback_if_due(now, true) == second_due);
    let paused: bool = kani::any();
    if !paused {
        assert!(first.take_fallback() == first_due.then_some(first_end));
        assert!(second.take_fallback() == second_due.then_some(second_end));
    }

    // An update for one offer can close the stream before the runner sleeps.
    let connected: bool = kani::any();
    let left = first.wake_for_stream(connected, paused);
    let right = second.wake_for_stream(connected, paused);
    let expected = match (first_due, second_due, connected) {
        (true, true, _) => Wake::Idle,
        (_, _, false) => Wake::Now,
        (true, false, true) => Wake::At(second_end),
        (false, true, true) => Wake::At(first_end),
        (false, false, true) => Wake::At(first_end.min(second_end)),
    };
    assert!(left.earliest(right) == expected);
    assert!(right.earliest(left) == expected);
    if !connected {
        let pending_first = paused || !first_due;
        let pending_second = paused || !second_due;
        assert!(first.queue_fallback_if_due(now, false) == pending_first);
        assert!(second.queue_fallback_if_due(now, false) == pending_second);
        assert!(first.wake_for_stream(false, true) == Wake::Idle);
        assert!(second.wake_for_stream(false, true) == Wake::Idle);
        assert!((first.wake_for_stream(true, false) == Wake::Now) == pending_first);
        assert!((second.wake_for_stream(true, false) == Wake::Now) == pending_second);
        assert!(first.take_fallback() == pending_first.then_some(first_end.min(now)));
        assert!(second.take_fallback() == pending_second.then_some(second_end.min(now)));
        assert!(first.wake_for_stream(false, false) == Wake::Idle);
        assert!(second.wake_for_stream(false, false) == Wake::Idle);
    }

    kani::cover!(!connected && paused && first_end == now && now < second_end);
    kani::cover!(!connected && !paused && first_end < now && now < second_end);
    kani::cover!(!connected && paused && second_end == now && now < first_end);
    kani::cover!(!connected && !paused && first_due && second_due);
    kani::cover!(!connected && !first_due && !second_due);
    kani::cover!(connected && paused && first_end < now && now < second_end);
    kani::cover!(connected && !paused && now < second_end && second_end < first_end);
    kani::cover!(connected && now < first_end && first_end < second_end);
    kani::cover!(connected && now < first_end && first_end == u64::MAX && second_end == first_end);
    kani::cover!(paused && now == u64::MAX && first_end == now && second_end == now);
}

#[kani::proof]
#[kani::unwind(2)]
fn only_a_matching_stream_closure_can_queue_a_pending_offer_once() {
    use crate::{DestinationAction, DestinationEvent, DestinationWait};

    let start: u64 = kani::any();
    let seconds: u16 = kani::any();
    let end = u128::from(start) + u128::from(seconds) * 1000;
    let deadline = u64::try_from(end).unwrap_or(u64::MAX);
    let mut wait = DestinationWait::new(start, seconds);
    let check = start.saturating_add(kani::any());
    let expired = check >= deadline;
    assert!(wait.queue_fallback_if_due(check, true) == expired);
    let cancelled: bool = kani::any();
    if cancelled {
        let action = wait.observe(check, DestinationEvent::Cancelled);
        assert!(action == DestinationAction::Ignore);
    }

    let app: u64 = kani::any();
    let first: u64 = kani::any();
    let second: u64 = kani::any();
    let loss = check.saturating_add(kani::any());
    let retry = loss.saturating_add(kani::any());
    let pending = !expired && !cancelled;
    let announced = wait.queue_for_closed_stream(loss, app, first);
    assert!(announced == (pending && app == first));
    let repeated = wait.queue_for_closed_stream(retry, app, second);
    assert!(repeated == (pending && app != first && app == second));
    assert!(!(announced && repeated));

    let first_match = if app == first {
        Some(loss)
    } else if app == second {
        Some(retry)
    } else {
        None
    };
    let queued = !cancelled && (expired || first_match.is_some());
    assert!(wait.fallback_queued() == queued);
    let resume = retry.saturating_add(kani::any());
    let ready = wait.queue_fallback_if_due(resume, true);
    let expected = match first_match {
        _ if cancelled => None,
        Some(at) if at < deadline => Some(at),
        _ if resume >= deadline => Some(deadline),
        _ => None,
    };
    assert!(ready == expected.is_some());
    assert!(wait.take_fallback() == expected);
    assert!(wait.take_fallback().is_none());
    let choice = wait.observe(resume, DestinationEvent::Choice);
    assert!((choice == DestinationAction::Accept) == (!cancelled && !ready));
    assert!(choice != DestinationAction::Fallback);
    assert!(!wait.queue_for_closed_stream(u64::MAX, app, app));

    kani::cover!(announced && app == second && loss < retry && retry < deadline);
    kani::cover!(announced && loss == deadline && retry > deadline);
    kani::cover!(announced && loss > deadline && expected == Some(deadline));
    kani::cover!(repeated && loss < retry && retry < deadline && expected == Some(retry));
    kani::cover!(repeated && retry > deadline && expected == Some(deadline));
    kani::cover!(app != first && app != second && choice == DestinationAction::Accept);
    kani::cover!(pending && app != first && app != second && resume > deadline);
    kani::cover!(expired && !cancelled && app == first && app == second);
    kani::cover!(cancelled && !expired && app == first && app != second);
    kani::cover!(cancelled && expired && first != app && second == app);
    kani::cover!(end > u128::from(u64::MAX) && announced && loss == u64::MAX);
}

#[kani::proof]
#[kani::unwind(2)]
fn crossed_answers_keep_the_first_winner_until_hangup() {
    use crate::{DialFork, DialForkOutcome as Outcome, DialForkState as State, DialToken};
    let count = 1 + kani::any::<u8>() % 16;
    let first = kani::any::<u8>().min(count - 1);
    let second = kani::any::<u8>().min(count - 1);
    let token = DialToken::new(kani::any(), kani::any());
    let timeout: u32 = kani::any();
    let start = kani::any::<u64>().min(u64::MAX - u64::from(timeout));
    let expires = start + u64::from(timeout);
    let earlier = start.max(kani::any());
    let later = earlier.max(kani::any());
    let hung_up: bool = kani::any();
    let Ok(mut group) = DialFork::new(token, count, start, Some(timeout)) else {
        assert!(false, "the group and deadline fit");
        return;
    };
    let Ok(answer) = group.answer(token, first, earlier) else {
        assert!(false, "the first phone belongs to the group");
        return;
    };
    let won = earlier < expires;
    let winner = State::Bridged { winner: first };
    let owned = if won { 1_u16 << first } else { 0 };
    let all = ((1_u32 << count) - 1) as u16;
    assert!(
        answer.outcome
            == if won {
                Outcome::Connect { winner: first }
            } else {
                Outcome::Continue
            }
    );
    assert!(answer.release == all ^ owned);
    let interim = if hung_up {
        group.cancel()
    } else {
        group.tick(later)
    };
    let connected = won && !hung_up;
    assert!(
        interim.outcome
            == if won && hung_up {
                Outcome::End
            } else {
                Outcome::Pending
            }
    );
    assert!(interim.release == if hung_up { owned } else { 0 });
    let before = group;
    let Ok(late) = group.answer(token, second, later) else {
        assert!(false, "late answers still identify a group member");
        return;
    };
    assert!(group == before && group.wake() == Wake::Idle);
    assert!(group.state() == if connected { winner } else { State::Ended });
    assert!(late.outcome == Outcome::Pending);
    let duplicate = connected && second == first;
    assert!(late.release == if duplicate { 0 } else { 1_u16 << second });

    let end = group.cancel();
    assert!(end.release == if connected { owned } else { 0 });
    assert!(
        end.outcome
            == if connected {
                Outcome::End
            } else {
                Outcome::Pending
            }
    );
    assert!(late.release & end.release == 0);
    assert!(answer.release | interim.release | end.release == all);
    assert!(group.state() == State::Ended && group.cancel().release == 0);
    kani::cover!(connected && count == 16 && first == 0 && second == 15 && earlier == later);
    kani::cover!(connected && count == 16 && first == 15 && second == 0 && later > expires);
    kani::cover!(duplicate && count == 1 && later == expires);
    kani::cover!(duplicate && count == 16 && first == 15 && later == u64::MAX);
    kani::cover!(won && hung_up && first == second && later < expires);
    kani::cover!(won && hung_up && first != second && earlier == later);
    kani::cover!(earlier == expires && first != second && !hung_up);
    kani::cover!(earlier > expires && first == second && hung_up);
    kani::cover!(timeout == 0 && earlier == start && later == start);
    kani::cover!(timeout == u32::MAX && connected && later == u64::MAX);
    kani::cover!(connected && earlier + 1 == expires && later == expires && first != second);
}

#[kani::proof]
#[kani::unwind(2)]
fn two_failed_phones_advance_once_unless_the_caller_hangs_up() {
    use crate::{DialFork, DialForkOutcome as Outcome, DialForkState as State, DialToken};
    let caller: u64 = kani::any();
    let attempt: u64 = kani::any();
    let token = DialToken::new(caller, attempt);
    let timeout = kani::any::<u32>().max(1);
    let start = kani::any::<u64>().min(u64::MAX - u64::from(timeout));
    let end = start + u64::from(timeout);
    let first = kani::any::<u8>() & 1;
    let second = 1 - first;
    let busy = kani::any::<u64>().clamp(start, end - 1);
    let late = busy.max(kani::any());
    let last = late.max(kani::any());
    let hangup: bool = kani::any();
    let Ok(mut fork) = DialFork::new(token, 2, start, Some(timeout)) else {
        assert!(false, "the ring deadline fits");
        return;
    };
    let Ok(rejected) = fork.failed(token, first, busy) else {
        assert!(false, "the first phone belongs to the group");
        return;
    };
    assert!(rejected.release == 1 << first && rejected.outcome == Outcome::Pending);
    let remaining = 1 << second;
    assert!(fork.state() == State::Dialing { pending: remaining } && fork.wake() == Wake::At(end));
    if hangup {
        let cancel = fork.cancel();
        assert!(cancel.release == remaining && cancel.outcome == Outcome::End);
    }
    let Ok(reply) = fork.answer(token, first, late) else {
        assert!(false, "the old reply identifies the first phone");
        return;
    };
    let expired = !hangup && late >= end;
    assert!(reply.release == if expired { 3 } else { 1 << first });
    assert!(
        reply.outcome
            == if expired {
                Outcome::Continue
            } else {
                Outcome::Pending
            }
    );
    let Ok(failure) = fork.failed(token, second, last) else {
        assert!(false, "the failure identifies the second phone");
        return;
    };
    assert!(failure.release == remaining);
    assert!(
        failure.outcome
            == if hangup || expired {
                Outcome::Pending
            } else {
                Outcome::Continue
            }
    );
    let advances = u8::from(reply.outcome == Outcome::Continue)
        + u8::from(failure.outcome == Outcome::Continue);
    assert!(advances == u8::from(!hangup));
    assert!(fork.state() == State::Ended && fork.wake() == Wake::Idle);
    assert!(fork.tick(last).outcome == Outcome::Pending && fork.cancel().release == 0);
    if !hangup {
        let next = DialToken::new(caller, attempt ^ kani::any::<u64>().max(1));
        let Ok(mut fallback) = DialFork::new(next, 1, last, None) else {
            assert!(false, "one phone needs no further deadline");
            return;
        };
        let before = fallback;
        assert!(fallback.answer(token, first, last) == Err(DialForkError::Stale));
        assert!(fallback.failed(token, second, last) == Err(DialForkError::Stale));
        assert!(fallback == before);
        let connected = fallback.answer(next, 0, last);
        assert!(connected.is_ok_and(
            |answer| answer.outcome == Outcome::Connect { winner: 0 } && answer.release == 0
        ));
        kani::cover!(first == 0 && last < end && late == busy);
        kani::cover!(first == 1 && last < end && busy < late);
        kani::cover!(late < end && last == end);
        kani::cover!(late < end && last > end);
        kani::cover!(late == end && last == end);
        kani::cover!(late > end && last == u64::MAX);
        kani::cover!(attempt == u64::MAX && end == u64::MAX && late < end);
        kani::cover!(attempt == 0 && timeout == u32::MAX && expired);
    }
    kani::cover!(hangup && last < end);
    kani::cover!(hangup && late == end);
    kani::cover!(hangup && late < end && last > end);
}
