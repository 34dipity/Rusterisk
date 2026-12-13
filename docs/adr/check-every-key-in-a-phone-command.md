---
date: 2026-12-13
status: proposed
---

# Check every key in a phone command

## Context

A [phone command](../../crates/core/src/digit_sequence.rs) holds up to 32 keys.
Short sequences exercise the first and last pauses.
They miss a dropped or unsupported key near the end of a full command.

## Decision

Use 33 loop iterations for checks that inspect all 32 keys and the loop exit.
Keep the existing bounds for other checks.
Check that every admitted key belongs to the negotiated [telephone events](https://www.rfc-editor.org/rfc/rfc4733.html#section-3.2).
Check the [send schedule](schedule-digits-at-their-transport-clock.md) from each valid position, including completion.
Keep the original time and memory limits.

## Alternatives

Testing a fixed long number would cover the last slot.
It would miss other key orders and negotiated event sets.

## Consequences

The proof must follow changes to the command length limit.
The transport still needs packet tests for report timing and repetition.

## Confirmation

Require reachable first, middle, and final positions.
Reject other loop bounds and test the last report at both supported event rates.
