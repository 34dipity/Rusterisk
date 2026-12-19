use super::{recording_lease, StorageError, Store};
use rusterisk_api::RecordingIfExists;
use rusterisk_test_support::{child_exit, Wait};
use std::{
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

/// Opens a store beside tests that start child processes.
///
/// A child process holds a copy of every open file until its own program starts.
/// A lock can outlast the file that took it for that moment.
pub(crate) fn open(root: &Path) -> Result<Store, StorageError> {
    let store = unlocked(Wait::Ready, || Store::open(root))?;
    // A recording needs the lock that the store held while it opened.
    unlocked(Wait::Ready, || recording_lease(root))?;
    Ok(store)
}

fn unlocked<T>(
    limit: Wait,
    mut attempt: impl FnMut() -> Result<T, StorageError>,
) -> Result<T, StorageError> {
    let started = Instant::now();
    loop {
        match attempt() {
            Err(StorageError::InUse) if started.elapsed() < limit.duration() => {
                std::thread::yield_now();
            }
            result => return result,
        }
    }
}

#[test]
fn a_store_opens_after_the_copy_of_its_lock_closes() -> Result<(), StorageError> {
    let directory = tempfile::tempdir()?;
    let store = open(directory.path())?;
    let mut copy = Some(store._lock.try_clone()?);
    drop(store);
    unlocked(Wait::Ready, || {
        let result = Store::open(directory.path());
        // The first attempt runs before the copy closes.
        copy = None;
        result
    })?;
    Ok(())
}

#[test]
fn a_lock_that_stays_open_is_reported() -> Result<(), StorageError> {
    let directory = tempfile::tempdir()?;
    let store = open(directory.path())?;
    let _copy = store._lock.try_clone()?;
    drop(store);
    assert!(matches!(
        unlocked(Wait::Quiet, || Store::open(directory.path())),
        Err(StorageError::InUse)
    ));
    Ok(())
}

#[test]
fn an_opened_store_records_while_child_processes_start() -> Result<(), StorageError> {
    let program = std::env::current_exe()?;
    std::thread::scope(|scope| {
        let children = scope.spawn(|| -> Result<(), StorageError> {
            for _ in 0..500 {
                let mut child = Command::new(&program)
                    .args(["--exact", "no_test_has_this_name"])
                    .stdout(Stdio::null())
                    .spawn()?;
                child_exit(&mut child, Wait::Ready)?;
            }
            Ok(())
        });
        let directory = tempfile::tempdir()?;
        while !children.is_finished() {
            let store = open(directory.path())?;
            store
                .prepare_recording("clip", 8000, RecordingIfExists::Fail)?
                .cancel()?;
        }
        children
            .join()
            .map_err(|_| std::io::Error::other("The thread that starts children panicked"))?
    })
}
