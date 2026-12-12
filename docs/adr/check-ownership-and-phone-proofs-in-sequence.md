---
date: 2026-12-12
status: proposed
---

# Check ownership and phone proofs in sequence

## Context

All 49 harnesses passed in the [bounded container](use-container-owned-disk-scratch-for-kani.md).
The native report exceeded the 8 MiB limit by 185,703 bytes.

## Decision

Keep the original 25 ownership checks together.
Include settings lifetimes, media acknowledgements, duplicate release notices, and [key sequences](check-every-key-in-a-phone-command.md) in the same run.
Run the [phone checks](prove-phone-transitions-from-valid-states.md) on the same source snapshot and image.
Give each run 450 seconds, separate writable output, and the existing memory and file limits.
Require the exact harnesses, assertions, solver, and reachable cover goals for each run.
Validate each native export before proceeding.
Keep both original files with the captured source when producing a reusable check.

## Alternatives

Raising the limit increases peak memory during validation.
A summary loses individual property results.

## Consequences

Both runs compile the core.
A completed run can't substitute for its companion.
A retained check with only one report needs a fresh run.
Revisit the division when either group approaches its limit.

## Confirmation

Reject omissions, substitutions, partial failures, and oversize reports in either group.
Check cleanup after interruption and verify both groups on the production core.
