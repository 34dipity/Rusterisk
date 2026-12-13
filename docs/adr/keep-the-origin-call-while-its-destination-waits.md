---
date: 2026-12-13
status: proposed
---

# Keep the origin call while its destination waits

## Context

An [app call](../call-api.md#place-and-end-a-call) reaches the source phone first.
A competing call can leave slots awaiting media release before the source answers.
An immediate refusal disconnects a caller who just answered.

## Decision

After pickup, apply the [forwarding admission rules](wait-for-media-release-before-forwarding-calls.md) to the entire destination.
Preserve the authorized route and call ID.
Include the wait in a local number's ring timeout.
For a trunk, use the source phone's timeout to limit admission after pickup.
Keep the [Session Initiation Protocol transaction timers](https://www.rfc-editor.org/rfc/rfc3261.html#section-17.1.1.2) once the request starts.
Keep the route pending through duplicate answers and retries.

## Alternatives

Reserving idle slots while the source rings could turn away other callers.

## Consequences

The caller can hear a delay after pickup.
Revisit the limit if providers require a separate admission policy.

## Confirmation

Exercise simultaneous releases, a full queue, repeated pickup, cancellation, and deadline expiry.
Check the displayed number and the actual trunk destination.
