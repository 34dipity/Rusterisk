---
date: 2026-12-13
status: proposed
---

# Bind tone completions to call generations

## Context

Each phone starts its [sequence counter](../../crates/core/src/digit_admission.rs) at zero.
Two phones can issue the same sequence number.
A completion pairs a call key with a token from the [tone scheduler](schedule-digits-at-their-transport-clock.md).

## Decision

Bind the server's tone outbox and its completion tokens to the call handle.
Check the handle before releasing a sequence number.
Keep the standalone constructor for independent sequences outside call control.

## Alternatives

Routing by the call key alone keeps tokens smaller.
A matching number would release another phone's admission if an adapter paired the wrong token with a live key.

## Consequences

Each command carries the generation through the existing transport.
The eight slots share one handle.
The wire format stays unchanged.
Revisit the identity if a call can replace its outbox without changing generations.

## Confirmation

Fill one phone's outbox and submit the other phone's token with the first phone's key.
Prove that only a matching generation and sequence release a slot.
