use super::{StorageError, Store};
use rusterisk_test_support::Wait;
use std::time::Instant;

/// Opens a store that the same test closed before.
///
/// A child process of another test holds a copy of every open file until its own program starts.
/// The closed store's lock can outlast the store for that moment.
pub(crate) fn unlocked(
    limit: Wait,
    mut open: impl FnMut() -> Result<Store, StorageError>,
) -> Result<Store, StorageError> {
    let started = Instant::now();
    loop {
        match open() {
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
    let store = Store::open(directory.path())?;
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
    let store = Store::open(directory.path())?;
    let _copy = store._lock.try_clone()?;
    drop(store);
    assert!(matches!(
        unlocked(Wait::Quiet, || Store::open(directory.path())),
        Err(StorageError::InUse)
    ));
    Ok(())
}
