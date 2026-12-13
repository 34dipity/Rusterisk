---
date: 2026-12-13
status: proposed
---

# Report routing before the phones ring

## Context

A [forward](wait-for-media-release-before-forwarding-calls.md) or [app fallback](keep-the-fallback-until-its-phones-can-ring.md) can wait for media release.
The previous state can still invite an app to choose a destination or show a phone that stopped ringing.

## Decision

Report `routing` and the selected destination while the call waits for slots.
Read the pending forward for both updates and snapshots.
Report `ringing` when the server starts the calls.
Generate the [OpenAPI schema](https://spec.openapis.org/oas/v3.2.0.html#schema-object) from the same [state type](../../crates/api/src/calls.rs) the Rust client reads.

## Alternatives

Reusing `awaiting_destination` would require apps to inspect another field before deciding whether to offer a choice.

## Consequences

Clients with an exhaustive [state enumeration](https://json-schema.org/draft/2020-12/json-schema-validation.html#section-6.1.2) must accept `routing`.
Revisit the state if callers can change a pending forward.

## Confirmation

Check the generated enumeration and event decoding.
Compare updates with a reconnect snapshot and a direct read.
Verify one ringing update after the whole group fits.
