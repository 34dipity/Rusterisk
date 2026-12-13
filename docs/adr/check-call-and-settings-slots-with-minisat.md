---
date: 2026-12-13
status: proposed
---

# Check call and settings slots with MiniSat

## Context

The [four Kani runs](check-media-tasks-in-a-separate-kani-run.md) share 900 seconds.
Checking a media release beside a live call took 69 seconds with [CaDiCaL](check-call-slots-with-the-bundled-cadical-solver.md) and 22 seconds with MiniSat in local trials.
Checking cancellation at the last settings generation took 91 seconds with Kissat and 30 seconds with MiniSat.

## Decision

Use [MiniSat](https://github.com/model-checking/kani/blob/kani-0.68.0/kani-driver/src/call_cbmc.rs#L413-L416) in C Bounded Model Checker (CBMC) 6.11.0 for the [call slots](../../crates/core/src/proofs/slots.rs) and [settings slots](../../crates/core/src/proofs/settings.rs).
Collect both modules in the slot report.
Keep Kissat 4.0.1 for the other three runs.
Keep every assertion, goal, loop bound, and resource limit.

## Alternatives

Keeping the previous assignments leaves less time for overlapping calls.
Using MiniSat for all ownership checks took 114 seconds for one phone command, close to the limit of 120 seconds.

## Consequences

The slot report grows.
Rerun saved checks that used the previous solver assignments.
Review the split when upgrading Kani or approaching a time or memory limit.

## Confirmation

Require the selected solver for each harness and each saved report.
Reject a missing version field even when the expected value is null.
Run all four groups on one snapshot within the [shared deadline](share-the-kani-deadline-across-proof-runs.md).
