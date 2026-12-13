---
date: 2026-12-13
status: proposed
---

# Cancel prepared calls before dialing

## Context

The [call API](../call-api.md) checks a request before the database [reserves its ID](retry-reserved-calls-before-dialing.md).
Call control can accept a hangup during storage.
The [delayed request](../../crates/server/src/runner/applications/origin_tests.rs) could then ring a phone after the app received [204 No Content](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.3.5).

## Decision

Track preparations by app and call ID.
Require the same source and number on retry.
Cancel every matching preparation before acknowledging the hangup.
Check cancellation in the same turn that admits the call.
Return [409 Conflict](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.10) for a cancelled request and keep any stored reservation.

## Alternatives

Waiting for storage inside call control would delay unrelated phones.
Checking cancellation just after the write would miss a hangup already in the control queue.

## Consequences

Outstanding preparations need bounded space until dispatch or abandonment.
Hangups cancel existing preparations.
Revisit the decision if hangups must also reserve unknown IDs.

## Confirmation

Queue a hangup before delivering a successful database reservation.
Check that no phone rings and the ID stays reserved.
Check cancellation in the [core decision](../../crates/core/src/origin_admission.rs) with Kani.
Compare the OpenAPI [operation summary](https://spec.openapis.org/oas/v3.2.0.html#operation-object) and [response bodies](https://spec.openapis.org/oas/v3.2.0.html#response-object) with the [HTTP test](../../crates/server/tests/call_api.rs).
