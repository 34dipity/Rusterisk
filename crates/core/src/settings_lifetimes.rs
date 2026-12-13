use core::num::NonZeroU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsGeneration {
    owner: u128,
    sequence: NonZeroU64,
    slot: SettingsSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsCandidate {
    owner: u128,
    sequence: NonZeroU64,
}

impl SettingsGeneration {
    #[cfg(kani)]
    pub(crate) fn proof_key(owner: u128, sequence: NonZeroU64, index: usize) -> Self {
        Self {
            owner,
            sequence,
            slot: SettingsSlot { index },
        }
    }

    /// Compares the domain and sequence without establishing token liveness.
    pub const fn matches_candidate(self, candidate: SettingsCandidate) -> bool {
        self.owner == candidate.owner && self.sequence.get() == candidate.sequence.get()
    }
}

impl SettingsCandidate {
    /// Checks domain membership and sequence order without establishing token liveness.
    pub const fn follows(self, generation: SettingsGeneration) -> bool {
        self.owner == generation.owner && self.sequence.get() > generation.sequence.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsSlot {
    index: usize,
}

impl SettingsSlot {
    pub const fn index(self) -> usize {
        self.index
    }
}

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub struct SettingsReference {
    generation: SettingsGeneration,
}

impl SettingsReference {
    pub const fn generation(&self) -> SettingsGeneration {
        self.generation
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SettingsError {
    Capacity,
    UnknownGeneration,
    UnknownCandidate,
    ReferenceCapacity,
    ForeignReference(SettingsReference),
    Unreferenced(SettingsReference),
}

impl SettingsError {
    pub fn into_reference(self) -> Option<SettingsReference> {
        match self {
            Self::ForeignReference(reference) | Self::Unreferenced(reference) => Some(reference),
            Self::Capacity
            | Self::UnknownGeneration
            | Self::UnknownCandidate
            | Self::ReferenceCapacity => None,
        }
    }
}

pub struct SettingsPublication {
    generation: SettingsGeneration,
    slot: SettingsSlot,
    retired: Option<SettingsSlot>,
}

impl SettingsPublication {
    pub const fn generation(&self) -> SettingsGeneration {
        self.generation
    }

    pub const fn slot(&self) -> SettingsSlot {
        self.slot
    }

    pub const fn retired_slot(&self) -> Option<SettingsSlot> {
        self.retired
    }
}

#[derive(Clone, Copy)]
struct Generation {
    sequence: NonZeroU64,
    references: u64,
}

pub struct SettingsLifetimes {
    sequence: NonZeroU64,
    current: SettingsGeneration,
    slots: [Option<Generation>; Self::CAPACITY],
    candidate: Option<SettingsCandidate>,
}

impl SettingsLifetimes {
    pub const CAPACITY: usize = 65;

    /// Callers must use a distinct owner for each settings lifetime domain.
    pub const fn new(owner: u128) -> Self {
        let current = SettingsGeneration {
            owner,
            sequence: NonZeroU64::MIN,
            slot: SettingsSlot { index: 0 },
        };
        let slots = const {
            let mut slots = [None; Self::CAPACITY];
            slots[0] = Some(Generation {
                sequence: NonZeroU64::MIN,
                references: 0,
            });
            slots
        };
        Self {
            sequence: NonZeroU64::MIN,
            current,
            slots,
            candidate: None,
        }
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn saturated_publication_state(
        owner: u128,
    ) -> (
        Self,
        [Option<SettingsReference>; Self::CAPACITY],
        SettingsCandidate,
    ) {
        let mut slots = [None; Self::CAPACITY];
        let mut references = [const { None }; Self::CAPACITY];
        let mut index = 0_usize;
        let mut current = Self::new(owner).current;
        let mut sequence = current.sequence;
        while index < Self::CAPACITY {
            let generation = SettingsGeneration {
                owner,
                sequence,
                slot: SettingsSlot { index },
            };
            current = generation;
            slots[index] = Some(Generation {
                sequence: generation.sequence,
                references: 1,
            });
            references[index] = Some(SettingsReference { generation });
            index = index.saturating_add(1);
            sequence = sequence.saturating_add(1);
        }
        let candidate = SettingsCandidate { owner, sequence };
        (
            Self {
                sequence: candidate.sequence,
                current,
                slots,
                candidate: Some(candidate),
            },
            references,
            candidate,
        )
    }

    #[cfg(kani)]
    pub(crate) fn lookup_state(current: SettingsGeneration) -> Self {
        let mut slots = [None; Self::CAPACITY];
        slots[current.slot.index] = Some(Generation {
            sequence: current.sequence,
            references: 0,
        });
        Self {
            current,
            slots,
            sequence: current.sequence,
            candidate: None,
        }
    }

    #[cfg(kani)]
    pub(crate) fn reference_count_state(
        owner: u128,
        references: u64,
    ) -> (Self, SettingsGeneration) {
        let mut settings = Self::new(owner);
        assert_eq!(settings.slots.len(), 65);
        let generation = settings.current;
        settings.slots[0] = Some(Generation {
            sequence: generation.sequence,
            references,
        });
        (settings, generation)
    }

    #[cfg(kani)]
    pub(crate) fn current_reference_count(&self) -> Option<u64> {
        self.slots[0].map(|retained| retained.references)
    }

    #[cfg(test)]
    pub(crate) fn matches_saturated_publication(
        &self,
        owner: u128,
        released_index: usize,
        publication: &SettingsPublication,
    ) -> bool {
        if released_index >= Self::CAPACITY - 1
            || self.current != publication.generation
            || publication.slot.index != released_index
            || publication.retired.is_some()
            || self.candidate.is_some()
        {
            return false;
        }
        let mut sequence = 0_u64;
        for (index, slot) in self.slots.iter().enumerate() {
            sequence = sequence.saturating_add(1);
            let Some(generation) = slot else {
                return false;
            };
            let (expected, references) = if index == released_index {
                (publication.generation.sequence.get(), 0)
            } else {
                (sequence, 1)
            };
            if generation.sequence.get() != expected || generation.references != references {
                return false;
            }
        }
        self.sequence == publication.generation.sequence
            && publication.generation.owner == owner
            && publication.generation.sequence.get() == sequence.saturating_add(1)
    }

    pub const fn current(&self) -> SettingsGeneration {
        self.current
    }

    pub fn slot(&self, generation: SettingsGeneration) -> Result<SettingsSlot, SettingsError> {
        self.slots
            .get(generation.slot.index)
            .copied()
            .flatten()
            .filter(|entry| {
                generation.owner == self.current.owner && entry.sequence == generation.sequence
            })
            .map(|_| generation.slot)
            .ok_or(SettingsError::UnknownGeneration)
    }

    fn available(&self) -> Result<SettingsSlot, SettingsError> {
        for index in 0..self.slots.len() {
            if self.slots[index]
                .is_none_or(|slot| slot.sequence == self.current.sequence && slot.references == 0)
            {
                return Ok(SettingsSlot { index });
            }
        }
        Err(SettingsError::Capacity)
    }

    pub fn prepare(&mut self) -> Result<SettingsCandidate, SettingsError> {
        if self.candidate.is_some() {
            return Err(SettingsError::Capacity);
        }
        self.available()?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(SettingsError::Capacity)?;
        let candidate = SettingsCandidate {
            owner: self.current.owner,
            sequence,
        };
        self.sequence = sequence;
        self.candidate = Some(candidate);
        Ok(candidate)
    }

    pub fn retain_unpublished(
        &mut self,
    ) -> Result<(SettingsReference, SettingsSlot), SettingsError> {
        if self.candidate.is_some() {
            return Err(SettingsError::Capacity);
        }
        let index = (0..self.slots.len())
            .find(|&index| self.slots[index].is_none())
            .ok_or(SettingsError::Capacity)?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(SettingsError::Capacity)?;
        let generation = SettingsGeneration {
            owner: self.current.owner,
            sequence,
            slot: SettingsSlot { index },
        };
        self.slots[index] = Some(Generation {
            sequence: generation.sequence,
            references: 1,
        });
        self.sequence = sequence;
        Ok((SettingsReference { generation }, SettingsSlot { index }))
    }

    pub fn cancel(&mut self, candidate: SettingsCandidate) -> Result<(), SettingsError> {
        if self.candidate != Some(candidate) {
            return Err(SettingsError::UnknownCandidate);
        }
        self.candidate = None;
        Ok(())
    }

    pub fn commit(
        &mut self,
        candidate: SettingsCandidate,
    ) -> Result<SettingsPublication, SettingsError> {
        if self.candidate != Some(candidate) {
            return Err(SettingsError::UnknownCandidate);
        }
        let available = self.available()?;
        let current = self.slot(self.current)?;
        let previous = self.slots[current.index].ok_or(SettingsError::UnknownGeneration)?;
        let retired = if previous.references == 0 {
            self.slots[current.index] = None;
            Some(current)
        } else {
            None
        };
        let generation = SettingsGeneration {
            owner: candidate.owner,
            sequence: candidate.sequence,
            slot: available,
        };
        self.slots[available.index] = Some(Generation {
            sequence: generation.sequence,
            references: 0,
        });
        self.current = generation;
        self.candidate = None;
        Ok(SettingsPublication {
            generation,
            slot: available,
            retired,
        })
    }

    pub fn retain(
        &mut self,
        generation: SettingsGeneration,
    ) -> Result<SettingsReference, SettingsError> {
        let slot = self.slot(generation)?;
        let mut retained = self.slots[slot.index].ok_or(SettingsError::UnknownGeneration)?;
        retained.references = retained
            .references
            .checked_add(1)
            .ok_or(SettingsError::ReferenceCapacity)?;
        self.slots[slot.index] = Some(retained);
        Ok(SettingsReference { generation })
    }

    pub fn release(
        &mut self,
        reference: SettingsReference,
    ) -> Result<Option<SettingsSlot>, SettingsError> {
        let Ok(SettingsSlot { index }) = self.slot(reference.generation) else {
            return Err(SettingsError::ForeignReference(reference));
        };
        let Some(mut retained) = self.slots[index] else {
            return Err(SettingsError::ForeignReference(reference));
        };
        let Some(remaining) = retained.references.checked_sub(1) else {
            return Err(SettingsError::Unreferenced(reference));
        };
        if remaining == 0 && reference.generation != self.current {
            self.slots[index] = None;
            Ok(Some(SettingsSlot { index }))
        } else {
            retained.references = remaining;
            self.slots[index] = Some(retained);
            Ok(None)
        }
    }
}

#[cfg(any(test, doctest))]
#[path = "settings_contracts.rs"]
mod contracts;

#[cfg(test)]
mod tests {
    use super::{SettingsCandidate, SettingsError, SettingsLifetimes, SettingsReference};

    fn reachable_saturated_publication(
        owner: u128,
    ) -> Result<
        (
            SettingsLifetimes,
            [Option<SettingsReference>; SettingsLifetimes::CAPACITY],
            SettingsCandidate,
        ),
        SettingsError,
    > {
        let mut settings = SettingsLifetimes::new(owner);
        let mut references: [Option<SettingsReference>; SettingsLifetimes::CAPACITY] =
            [const { None }; SettingsLifetimes::CAPACITY];
        for reference in references.iter_mut().take(SettingsLifetimes::CAPACITY - 1) {
            *reference = Some(settings.retain(settings.current())?);
            let candidate = settings.prepare()?;
            settings.commit(candidate)?;
        }
        let candidate = settings.prepare()?;
        references[SettingsLifetimes::CAPACITY - 1] = Some(settings.retain(settings.current())?);
        Ok((settings, references, candidate))
    }

    #[test]
    fn each_slot_stores_only_a_sequence_and_reference_count() {
        assert_eq!(
            core::mem::size_of::<Option<super::Generation>>(),
            core::mem::size_of::<[u64; 2]>()
        );
    }

    #[test]
    fn a_mismatched_slot_cannot_borrow_or_release_another_generation() -> Result<(), SettingsError>
    {
        let mut settings = SettingsLifetimes::new(1);
        let original = settings.current();
        let live = settings.retain(original)?;
        let (private, slot) = settings.retain_unpublished()?;
        for slot in [slot, super::SettingsSlot { index: usize::MAX }] {
            let generation = super::SettingsGeneration { slot, ..original };
            assert_eq!(
                settings.slot(generation),
                Err(SettingsError::UnknownGeneration)
            );
            assert_eq!(
                settings.retain(generation),
                Err(SettingsError::UnknownGeneration)
            );
            assert_eq!(
                settings.release(SettingsReference { generation }),
                Err(SettingsError::ForeignReference(SettingsReference {
                    generation
                }))
            );
        }
        assert_eq!(settings.release(live)?, None);
        assert_eq!(settings.release(private)?, Some(slot));
        Ok(())
    }

    #[test]
    fn generation_exhaustion_refuses_preparation_without_changing_publication() {
        let mut settings = SettingsLifetimes::new(1);
        let current = settings.current();
        settings.sequence = core::num::NonZeroU64::MAX;
        assert_eq!(settings.prepare(), Err(SettingsError::Capacity));
        assert_eq!(settings.current(), current);
        assert!(settings.candidate.is_none());
    }

    #[test]
    fn reference_exhaustion_keeps_the_published_generation() -> Result<(), SettingsError> {
        let mut settings = SettingsLifetimes::new(1);
        let current = settings.current();
        settings.slots[0]
            .as_mut()
            .ok_or(SettingsError::UnknownGeneration)?
            .references = u64::MAX;
        assert!(matches!(
            settings.retain(current),
            Err(SettingsError::ReferenceCapacity)
        ));
        assert_eq!(settings.current(), current);
        assert_eq!(
            settings.slots[0].map(|slot| slot.references),
            Some(u64::MAX)
        );
        Ok(())
    }

    #[test]
    fn saturated_assurance_state_matches_the_reachable_publication_state(
    ) -> Result<(), SettingsError> {
        let owner = 17;
        let (reachable, references, candidate) = reachable_saturated_publication(owner)?;
        let (modeled, modeled_references, modeled_candidate) =
            SettingsLifetimes::saturated_publication_state(owner);

        assert_eq!(candidate, modeled_candidate);
        assert_eq!(reachable.sequence, modeled.sequence);
        assert_eq!(reachable.current, modeled.current);
        assert_eq!(reachable.candidate, modeled.candidate);
        for (actual, expected) in reachable.slots.iter().zip(&modeled.slots) {
            assert_eq!(
                actual.map(|generation| (generation.sequence, generation.references)),
                expected.map(|generation| (generation.sequence, generation.references))
            );
        }
        for (actual, expected) in references.iter().zip(&modeled_references) {
            assert_eq!(
                actual.as_ref().map(SettingsReference::generation),
                expected.as_ref().map(SettingsReference::generation)
            );
        }
        Ok(())
    }

    #[test]
    fn every_retired_slot_is_reused_without_invalidating_other_references(
    ) -> Result<(), SettingsError> {
        let owner = 23;
        for released_index in 0..SettingsLifetimes::CAPACITY - 1 {
            let (mut settings, mut references, candidate) = reachable_saturated_publication(owner)?;
            let released = references[released_index]
                .take()
                .ok_or(SettingsError::Capacity)?;
            assert!(settings.release(released)?.is_some());
            let publication = settings.commit(candidate)?;
            assert!(settings.matches_saturated_publication(owner, released_index, &publication));
        }
        Ok(())
    }

    #[test]
    fn an_unreferenced_handle_survives_rejection_without_changing_the_slot(
    ) -> Result<(), SettingsError> {
        let mut settings = SettingsLifetimes::new(1);
        let generation = settings.current();
        let slot = settings.slot(generation)?;
        let reference = SettingsReference { generation };
        let Err(error) = settings.release(reference) else {
            return Err(SettingsError::UnknownGeneration);
        };
        assert!(matches!(&error, SettingsError::Unreferenced(_)));
        let recovered = error
            .into_reference()
            .ok_or(SettingsError::UnknownGeneration)?;
        assert_eq!(recovered.generation(), generation);
        assert_eq!(settings.slot(generation)?, slot);
        assert_eq!(
            settings.slots[slot.index].map(|retained| retained.references),
            Some(0)
        );
        let Err(repeated) = settings.release(recovered) else {
            return Err(SettingsError::UnknownGeneration);
        };
        assert!(matches!(&repeated, SettingsError::Unreferenced(_)));
        assert_eq!(
            repeated
                .into_reference()
                .map(|reference| reference.generation()),
            Some(generation)
        );
        assert_eq!(settings.current(), generation);
        Ok(())
    }
}
