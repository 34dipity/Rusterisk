---
date: 2026-12-13
status: proposed
---

# Cancel prepared calls before dialing

## Context

The [call API](../call-api.md) checks a request before the database [reserves its ID](retry-reserved-calls-before-dialing.md).
Call control can finish a hangup while the reservation is in progress.
The [delayed request](../../crates/server/src/runner/applications/origin_tests.rs) could then ring a phone after the app received [204 No Content](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.3.5).

## Decision

Track preparation by app and call ID until call control decides whether to dial.
Cancel every matching preparation before acknowledging the hangup.
Check cancellation in the same turn that admits the call.
Return [409 Conflict](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.10) for a cancelled request and keep any stored reservation.

## Alternatives

Serializing the database write with the hangup would order both operations but delay unrelated phones.
Checking cancellation just after the write would miss a hangup already in the control queue.

## Consequences

Outstanding preparations need bounded space until dispatch or abandonment.
A hangup applies to requests that call control has already prepared.
Revisit the decision if a hangup must also prevent future use of an unknown ID.

## Confirmation

Queue a hangup before delivering a successful database reservation.
Check that no phone rings and the ID stays reserved.
Check cancellation in the [core decision](../../crates/core/src/origin_admission.rs) with Kani.
