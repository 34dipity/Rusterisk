---
date: 2026-12-13
status: proposed
---

# Check media tasks in a separate Kani run

## Context

The [phone run](check-call-slots-with-the-bundled-cadical-solver.md) grew to 40 harnesses.
Docker reported that the container ran out of memory after 27 phone checks.
The developer command stopped with 65 of 78 harnesses complete.

## Decision

Run the seven [media task checks](../../crates/core/src/proofs/media.rs) together in a fresh container.
Keep Kissat for media tasks and keep the solver assignments for ownership, call slots, and phones.
Use one source snapshot, one image, and the [shared deadline](share-the-kani-deadline-across-proof-runs.md) of 900 seconds.
Require four complete reports and every cover goal.

## Alternatives

A larger container would exceed the 2 GiB limit.
A trial of CaDiCaL reached the 120-second limit for the check that starts an eligible task.

## Consequences

The extra run compiles the core again.
Repeat saved checks that lack the media task report.
Review the grouping if any run approaches the memory limit or the shared deadline.

## Confirmation

Reject a missing report or a media task result in the phone report.
Run every harness with the existing memory and time limits.
