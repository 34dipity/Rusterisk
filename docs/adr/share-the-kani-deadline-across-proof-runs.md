---
date: 2026-12-13
status: proposed
---

# Share the Kani deadline across proof runs

## Context

With 68 harnesses, the [fixed split](check-ownership-and-phone-proofs-in-sequence.md) stopped the ownership run during its last check.
A repeat finished that run early and stopped the phone run after 33 of 35 checks.
Each timeout left the result incomplete.

## Decision

Use one monotonic deadline of 900 seconds for the sequential runs.
Limit each run to the lesser of 510 seconds and the remaining whole seconds.
Reserve 20 seconds of each allowance for stopping the container and collecting its result.
Keep the 120-second harness limit and the [solver and resource limits](use-container-owned-disk-scratch-for-kani.md).
Require both reports from the same source and image.

## Alternatives

Increasing both fixed allowances would extend the total deadline.
A third run would compile the same core again.

## Consequences

The second run can use time left by the first.
A long first run reduces the remaining time.
Revisit the workload if the combined checks approach the deadline.

## Confirmation

Test the cap, elapsed time, rounding, and refusal when the remaining allowance is too short.
Check the preview and run both suites.
