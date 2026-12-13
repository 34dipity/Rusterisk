use crate::{SettingsError, SettingsGeneration, SettingsLifetimes};
use core::num::NonZeroU64;

fn sequence() -> NonZeroU64 {
    NonZeroU64::new(kani::any()).unwrap_or(NonZeroU64::MIN)
}

fn slot_index() -> usize {
    usize::from(kani::any::<u8>()).min(SettingsLifetimes::CAPACITY - 1)
}

#[kani::proof]
#[kani::unwind(2)]
fn lookup_matches_domain_slot_and_generation_at_full_capacity() {
    let index = slot_index();
    let owner: u128 = kani::any();
    let current = sequence();
    let published = SettingsGeneration::proof_key(owner, current, index);
    let settings = SettingsLifetimes::lookup_state(published);
    let probe: usize = kani::any();
    let domain: u128 = kani::any();
    let revision = sequence();
    let token = SettingsGeneration::proof_key(domain, revision, probe);
    let selected = settings.slot(token);
    let same = index == probe && owner == domain && current == revision;
    if same {
        assert!(selected.map(|slot| slot.index()) == Ok(index));
    } else {
        assert!(selected == Err(SettingsError::UnknownGeneration));
    }
    kani::cover!(same && index == 64);
    kani::cover!(index == probe && owner == domain && current > revision);
    kani::cover!(index == probe && owner != domain && current == revision);
    kani::cover!(index != probe && probe < 65 && owner == domain && current == revision);
    kani::cover!(probe == SettingsLifetimes::CAPACITY);
    kani::cover!(probe == usize::MAX && owner == domain && current == revision);
}

#[kani::proof]
#[kani::unwind(3)]
fn a_retained_generation_survives_publication_from_any_settings_slot() {
    let index = slot_index();
    let owner: u128 = kani::any();
    let revision = sequence();
    let current = SettingsGeneration::proof_key(owner, revision, index);
    let mut settings = SettingsLifetimes::lookup_state(current);
    let Ok(reference) = settings.retain(current) else {
        assert!(false, "the published generation must be available");
        return;
    };
    let prepared = settings.prepare();
    let Some(next) = revision.checked_add(1) else {
        assert!(prepared == Err(SettingsError::Capacity));
        assert!(matches!(
            settings.retain_unpublished(),
            Err(SettingsError::Capacity)
        ));
        assert!(settings.current() == current);
        assert!(settings.release(reference) == Ok(None));
        assert!(settings.slot(current).map(|slot| slot.index()) == Ok(index));
        kani::cover!(index == 64);
        return;
    };
    let Ok(candidate) = prepared else {
        assert!(false, "an empty slot must accept the next generation");
        return;
    };
    assert!(candidate.follows(current));
    assert!(settings.prepare() == Err(SettingsError::Capacity));
    assert!(matches!(
        settings.retain_unpublished(),
        Err(SettingsError::Capacity)
    ));
    assert!(settings.current() == current);
    let Ok(publication) = settings.commit(candidate) else {
        assert!(false, "the prepared replacement must commit");
        return;
    };
    let slot = publication.slot();
    let successor = SettingsGeneration::proof_key(owner, next, slot.index());
    assert!(slot.index() != index);
    assert!(publication.generation() == successor);
    assert!(publication.retired_slot().is_none());
    assert!(settings.current() == successor);
    assert!(settings.slot(current).map(|slot| slot.index()) == Ok(index));
    assert!(
        settings
            .release(reference)
            .map(|retired| retired.map(|entry| entry.index()))
            == Ok(Some(index))
    );
    assert!(settings.slot(current) == Err(SettingsError::UnknownGeneration));
    assert!(settings.slot(successor) == Ok(slot));
    kani::cover!(index == 0 && slot.index() == 1);
    kani::cover!(index == 64 && slot.index() == 0);
    kani::cover!(next == NonZeroU64::MAX);
}

#[kani::proof]
#[kani::unwind(3)]
fn unpublished_settings_never_replace_the_current_generation() {
    let index = slot_index();
    let owner: u128 = kani::any();
    let revision = sequence();
    let current = SettingsGeneration::proof_key(owner, revision, index);
    let mut settings = SettingsLifetimes::lookup_state(current);
    let result = settings.retain_unpublished();
    assert!(settings.current() == current);
    assert!(settings.slot(current).map(|slot| slot.index()) == Ok(index));
    let Some(next) = revision.checked_add(1) else {
        assert!(matches!(result, Err(SettingsError::Capacity)));
        assert!(settings.prepare() == Err(SettingsError::Capacity));
        kani::cover!(index == 0);
        return;
    };
    let Ok((reference, slot)) = result else {
        assert!(false, "an empty slot must accept an unpublished generation");
        return;
    };
    let private = reference.generation();
    assert!(slot.index() != index);
    assert!(private == SettingsGeneration::proof_key(owner, next, slot.index()));
    assert!(settings.slot(private) == Ok(slot));
    assert!(settings.release(reference) == Ok(Some(slot)));
    assert!(settings.slot(private) == Err(SettingsError::UnknownGeneration));
    assert!(settings.current() == current);
    assert!(settings.slot(current).map(|slot| slot.index()) == Ok(index));
    let prepared = settings.prepare();
    match &prepared {
        Ok(candidate) => assert!(candidate.follows(private) && next < NonZeroU64::MAX),
        Err(error) => assert!(*error == SettingsError::Capacity && next == NonZeroU64::MAX),
    }
    kani::cover!(index == 0 && slot.index() == 1);
    kani::cover!(index == 64 && prepared.is_ok());
    kani::cover!(next == NonZeroU64::MAX && prepared.is_err());
}

#[kani::proof]
#[kani::unwind(66)]
fn a_full_table_commits_only_into_the_slot_that_lost_its_last_reference() {
    let owner: u128 = kani::any();
    let (mut settings, mut references, candidate) =
        SettingsLifetimes::saturated_publication_state(owner);
    let prior = settings.current();
    let index = slot_index();
    let probe = slot_index();
    let Some(observed) = references[probe]
        .as_ref()
        .map(crate::SettingsReference::generation)
    else {
        assert!(false, "every occupied slot must have its reference");
        return;
    };
    assert!(matches!(
        settings.commit(candidate),
        Err(SettingsError::Capacity)
    ));
    assert!(settings.current() == prior);
    assert!(settings.slot(observed).map(|slot| slot.index()) == Ok(probe));
    let Some(reference) = references[index].take() else {
        assert!(false, "the selected reference must still be live");
        return;
    };
    let previous = reference.generation();
    let held_current = previous == prior;
    let Ok(freed) = settings.release(reference) else {
        assert!(false, "a failed publication must preserve every reference");
        return;
    };
    assert!(freed.map(|slot| slot.index()) == (!held_current).then_some(index));
    let Ok(published) = settings.commit(candidate) else {
        assert!(false, "the pending replacement must remain available");
        return;
    };
    assert!(published.slot().index() == index);
    assert!(published.retired_slot() == held_current.then_some(published.slot()));
    assert!(settings.current() == published.generation());
    assert!(settings.current().matches_candidate(candidate));
    assert!(settings.slot(settings.current()) == Ok(published.slot()));
    assert!(settings.slot(previous) == Err(SettingsError::UnknownGeneration));
    if probe != index {
        assert!(settings.slot(observed).map(|slot| slot.index()) == Ok(probe));
    }
    kani::cover!(held_current && index == 64 && probe == 0);
    kani::cover!(!held_current && index == 0 && probe == 64);
    kani::cover!(!held_current && index == 63 && probe == 63);
    kani::cover!(owner == u128::MAX && probe != index && index > 0 && index < 63);
}

#[kani::proof]
#[kani::unwind(3)]
fn cancelled_reloads_never_reuse_a_generation_at_the_counter_limit() {
    use SettingsError::{Capacity, UnknownCandidate, UnknownGeneration};

    let owner: u128 = kani::any();
    let revision = sequence();
    let initial = SettingsGeneration::proof_key(owner, revision, 0);
    let mut settings = SettingsLifetimes::lookup_state(initial);
    let first = settings.prepare();
    if revision == NonZeroU64::MAX {
        assert!(first == Err(Capacity));
        assert!(settings.current() == initial);
        kani::cover!(owner == u128::MAX);
        return;
    }
    let Ok(cancelled) = first else {
        assert!(false, "the counter has room for a candidate");
        return;
    };
    let Ok(call) = settings.retain(initial) else {
        assert!(
            false,
            "a call can retain the current settings during preparation"
        );
        return;
    };
    assert!(settings.cancel(cancelled).is_ok());
    let ended: bool = kani::any();
    let active = if ended {
        assert!(settings.release(call) == Ok(None));
        None
    } else {
        Some(call)
    };

    let retry = settings.prepare();
    assert!(settings.cancel(cancelled) == Err(UnknownCandidate));
    assert!(matches!(settings.commit(cancelled), Err(UnknownCandidate)));
    assert!(settings.current() == initial);
    assert!(settings.slot(initial).map(|slot| slot.index()) == Ok(0));
    let Some(next) = revision.checked_add(2) else {
        assert!(retry == Err(Capacity));
        assert!(matches!(settings.retain_unpublished(), Err(Capacity)));
        if let Some(call) = active {
            assert!(settings.release(call) == Ok(None));
        }
        assert!(settings.current() == initial);
        kani::cover!(ended && retry.is_err());
        kani::cover!(!ended && retry.is_err());
        return;
    };
    let Ok(candidate) = retry else {
        assert!(false, "a new candidate still fits");
        return;
    };
    assert!(candidate != cancelled && candidate.follows(initial));
    let Ok(publication) = settings.commit(candidate) else {
        assert!(false, "a stale candidate must leave the new one intact");
        return;
    };
    let slot = usize::from(!ended);
    let expected = SettingsGeneration::proof_key(owner, next, slot);
    assert!(settings.current() == expected && publication.generation() == expected);
    assert!(publication.slot().index() == slot);
    assert!(publication.retired_slot().map(|slot| slot.index()) == ended.then_some(0));
    if let Some(call) = active {
        assert!(settings.slot(call.generation()).map(|slot| slot.index()) == Ok(0));
        assert!(
            settings
                .release(call)
                .map(|old| old.map(|slot| slot.index()))
                == Ok(Some(0))
        );
    }
    assert!(settings.slot(initial) == Err(UnknownGeneration));
    assert!(settings.slot(expected) == Ok(publication.slot()));
    assert!(settings.retain(initial) == Err(UnknownGeneration));
    kani::cover!(next == NonZeroU64::MAX && ended);
    kani::cover!(next == NonZeroU64::MAX && !ended);
    kani::cover!(revision == NonZeroU64::MIN && ended);
    kani::cover!(revision == NonZeroU64::MIN && !ended);
    kani::cover!(revision.get() == u64::from(u32::MAX) && owner == 0 && ended);
    kani::cover!(next.get() == 1_u64 << 63 && owner == u128::MAX && !ended);
}
