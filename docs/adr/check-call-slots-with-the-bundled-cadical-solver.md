---
date: 2026-12-13
status: proposed
---

# Check call slots with the bundled CaDiCaL solver

## Context

The [shared deadline](share-the-kani-deadline-across-proof-runs.md) interrupted a run after 71 of 73 harnesses.
The seven slot checks finished faster with CaDiCaL.
Two phone checks timed out with CaDiCaL.

## Decision

Run ownership, [call slots](../../crates/core/src/proofs/slots.rs), and phone checks in sequence on one source snapshot and image.
Select the [CaDiCaL solver](https://github.com/model-checking/kani/blob/kani-0.68.0/kani-driver/src/call_cbmc.rs) in C Bounded Model Checker (CBMC) for call slots.
Keep [Kissat 4.0.1](use-container-owned-disk-scratch-for-kani.md) for ownership and phones.
Keep every assertion, cover goal, loop bound, and resource limit.
Check CBMC 6.11.0 and the resolved solver for every harness.
Kani reports a null version for the built-in solver.
Bind each retained report to its suite and solver.

## Alternatives

A longer deadline increases the resource budget.
Switching all checks risks losing coverage of tone completion and playback order.

## Consequences

A third run compiles the core again.
Repeat retained checks that lack any of the three reports or their solver assignments.
Review the split if a run approaches its limit.

## Confirmation

Reject missing reports, swapped solvers, unexpected versions, and partial runs.
Check all registered goals within 900 seconds.
