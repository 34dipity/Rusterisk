---
date: 2026-12-13
status: proposed
---

# Limit parallel Kani checks to ownership and phone calls

## Context

With [one worker](verify-call-ownership-in-bounded-kani-containers.md), the [shared deadline](share-the-kani-deadline-across-proof-runs.md) stopped the run after 73 of 96 harnesses.
Two workers exhausted 2 GiB during terminal cleanup and again when a transfer overlapped the check for a late tone completion.

## Decision

Use [two Kani workers](https://github.com/model-checking/kani/blob/kani-0.68.0/kani-driver/src/args/mod.rs#L276-L281) for ownership and phone calls.
Share one loop across the [two terminal cases](separate-terminal-prefix-from-closure-proofs.md).
Keep four arbitrary operations in each case and check the entire call after each operation on an ended call.

Run the eight-slot tone reuse check with the [slot checks](check-call-and-settings-slots-with-minisat.md) under MiniSat.
Keep one worker for slots and [media tasks](check-media-tasks-in-a-separate-kani-run.md).
Run one container at a time with the same deadlines, two processors, and 2 GiB of memory.

## Alternatives

A separate tone run adds another compilation and report.
Extending the deadline increases machine use.

## Consequences

Concurrent checks share memory.
Repeat saved runs that lack worker counts.
Review the grouping after a memory or time limit stops verification.

## Confirmation

Check the worker counts in the command and reject inconsistent saved counts.
Require all four reports and every assertion and cover goal from the captured source.
