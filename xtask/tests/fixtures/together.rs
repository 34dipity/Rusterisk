use std::{fmt::Debug, sync::Barrier, thread};

const WORKERS: usize = 8;

pub fn failures<E: Debug>(
    rounds: usize,
    operation: impl Fn() -> Result<(), E> + Sync,
) -> Vec<String> {
    let start = Barrier::new(WORKERS);
    let run = || {
        (0..rounds)
            .filter_map(|_| {
                start.wait();
                operation().err().map(|error| format!("{error:?}"))
            })
            .collect::<Vec<_>>()
    };
    thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS).map(|_| scope.spawn(run)).collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| ["a worker panicked".to_owned()].to_vec())
            })
            .collect()
    })
}
