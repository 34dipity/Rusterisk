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
    ) -> Option<ForwardWait> {
        let enough = free >= self.required;
        let pending = !enough && free as u128 + retiring as u128 >= self.required as u128;
        let wake = if pending {
            Wake::At(self.deadline)
        } else {
            Wake::Now
        };
        assert_eq!(plan.required(), self.required);
        assert_eq!(plan.wake(free, retiring), wake);
        let on_time = now < self.deadline;
        match plan.decide(now, free, retiring) {
            ForwardAction::Ring { since } => {
                assert!(on_time && enough);
                assert_eq!(since, self.since);
                None
            }
            ForwardAction::Wait(wait) => {
                assert!(on_time && pending);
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
fn forwarding_waits_only_for_releasing_slots_and_preserves_the_deadline() {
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
    let waiting = request.check(plan, now, available, releasing);
    kani::cover!(available == 16 && required == 16 && now < deadline);
    kani::cover!(deadline == u64::MAX && available >= required && now == deadline);
    kani::cover!(available == 1 && required == 3 && releasing == 1 && now < deadline);
    if let Some(wait) = waiting {
        let later = now.saturating_add(kani::any());
        let free = kani::any();
        let retiring = kani::any();
        let pending = request.check(wait, later, free, retiring);
        kani::cover!(
            available == 0 && releasing == 2 && required == 1 && free == 1 && later < deadline
        );
        kani::cover!(later == deadline && free == required);
        kani::cover!(required == 16 && free == 15 && retiring == 1 && pending.is_some());
        kani::cover!(free == 0 && retiring == 0 && later < deadline);
    }
}
