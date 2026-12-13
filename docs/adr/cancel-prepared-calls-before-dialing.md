---
date: 2026-12-13
status: proposed
---

# Cancel prepared calls before dialing

## Context

A hangup can interrupt a [call ID reservation](retry-reserved-calls-before-dialing.md).
A [delayed request](../../crates/server/src/runner/applications/origin_tests.rs) could ring a phone after the [API](../call-api.md) returned [204 No Content](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.3.5).

## Decision

Use one channel for requests with the same app, call ID, source, and number.
Invalidate every receiver before acknowledging a hangup.
At dispatch, require a receiver from the [current preparation](../../crates/server/src/runner/applications.rs).
Return [409 Conflict](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.10) after cancellation and keep any stored reservation.

## Alternatives

Blocking on storage delays unrelated calls.
Checking immediately after storage misses queued hangups.

## Consequences

The request queue capacity bounds outstanding preparations.
Closing the last receiver releases the preparation.
Revisit the decision if hangups must reserve unknown IDs.

## Confirmation

Queue a hangup during storage.
Check that no phone rings and the ID stays reserved.
Test rejection of another runner's receipt for an identical request.
Check cancellation in the [core decision](../../crates/core/src/origin_admission.rs) with Kani.
Compare the OpenAPI [operation summary](https://spec.openapis.org/oas/v3.2.0.html#operation-object) and [response bodies](https://spec.openapis.org/oas/v3.2.0.html#response-object) with the [HTTP test](../../crates/server/tests/call_api.rs).
