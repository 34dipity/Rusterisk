---
date: 2026-12-13
status: proposed
---

# Check full tone commands in a separate Kani run

## Context

One [parallel ownership run](limit-parallel-kani-checks-to-ownership-and-phone-calls.md) passed, but a repeat exhausted 2 GiB after 27 of 29 checks.
Removing the counter check still exhausted memory when the two checks for 32 keys overlapped.
The two checks passed together in a fresh container.

## Decision

Run the [full commands and counter](../../crates/core/src/proofs/digits.rs) with their [wake check](../../crates/core/src/proofs.rs) in a fresh container.
Use one Kani worker with Kissat for the four checks.
Keep two workers for the remaining ownership checks.
All five runs share the same [snapshot and deadline](share-the-kani-deadline-across-proof-runs.md).

## Alternatives

Running all ownership checks sequentially also prevents overlap.
It gives up parallel execution for 25 other checks.

## Consequences

The extra run compiles the core again.
Repeat saved checks that lack the tone report.
Review the split if a check reaches a resource limit.

## Confirmation

Require the four tone checks and all 23 cover goals in a separate report.
Reject incomplete reports and altered worker counts.
Run the full set within 900 seconds at 2 GiB per container.
