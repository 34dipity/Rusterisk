use std::{fmt::Debug, sync::Barrier, thread};

const WORKERS: usize = 8;

pub fn failures<E: Debug>(
    rounds: usize,
    operation: impl Fn() -> Result<(), E> + Sync,
) -> Vec<String> {
    (0..rounds).flat_map(|_| round(&operation)).collect()
}

fn round<E: Debug>(operation: &(impl Fn() -> Result<(), E> + Sync)) -> Vec<String> {
    let start = Barrier::new(WORKERS);
    let run = || {
        start.wait();
        operation().err().map(|error| format!("{error:?}"))
    };
    thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS).map(|_| scope.spawn(run)).collect();
        workers
            .into_iter()
            .filter_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Some("a worker panicked".to_owned()))
            })
            .collect()
    })
}

#[test]
fn a_panic_in_the_first_round_is_reported_after_the_last() {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let failures = failures::<()>(3, || {
        let earlier = calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(earlier > 0, "the first call stops its worker");
        Ok(())
    });
    assert_eq!(failures, ["a worker panicked"]);
    assert_eq!(calls.into_inner(), 3 * WORKERS);
}
