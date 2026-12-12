use crate::{SettingsError, SettingsGeneration, SettingsLifetimes};
use core::num::NonZeroU64;

fn sequence() -> NonZeroU64 {
    NonZeroU64::new(kani::any()).unwrap_or(NonZeroU64::MIN)
}

#[kani::proof]
#[kani::unwind(2)]
fn lookup_matches_domain_slot_and_generation_at_full_capacity() {
    let index = usize::from(kani::any::<u8>()) % SettingsLifetimes::CAPACITY;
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
