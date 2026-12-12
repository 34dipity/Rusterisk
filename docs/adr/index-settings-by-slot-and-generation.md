---
date: 2026-12-12
status: proposed
---

# Index settings by slot and generation

## Context

Calls can keep their starting settings across reloads.
Looking up a generation scans up to 65 entries.
Two [production capacity proofs](verify-settings-at-production-capacity.md) exceeded the memory limit during reference operations.

## Decision

Record the selected slot in each generation when allocating it.
Check the domain, slot, and sequence before retaining or releasing a reference.
Store only the sequence and reference count in each occupied entry.
Choose the publication slot at commit because calls can start after preparation.

## Alternatives

Repeated searches preserve locality in short traces but duplicate work for each live call.
A separate map would require another allocation or fixed capacity.

## Consequences

A generation lookup checks one entry.
A retired generation remains invalid after reuse.
Allocation still searches for the first eligible slot.

## Confirmation

Test foreign domains, stale generations, and reuse of every retired slot.
Run the production capacity proofs under the existing resource limits.
