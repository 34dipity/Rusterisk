---
date: 2026-12-13
status: proposed
---

# Retry reserved calls before dialing

## Context

The [call API](../call-api.md) reserves an ID before it rings a phone.
An incoming call can take the last available slot while the database records the reservation.
A permanent conflict would prevent a [retry](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.2.2) after a [temporary refusal](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.6.4).

## Decision

Check admission before reserving a new ID and again before dialing.
Keep the database reservation.
Use the bounded reply cache for requests that lost capacity before dialing.
Only a matching app, ID, source and number can retry a pending request.
Check current permissions again.
Consume the pending request before publishing a call.
Return existing results for matching calls.

## Alternatives

Deleting the reservation after a lost reply can repeat a call that already started.
Waiting for storage inside call control would delay unrelated phones.

## Consequences

Cache eviction or restart removes permission to retry a pending reservation.
Reconsider if callers need recovery across restarts.

## Confirmation

Interrupt admission between reservation and dialing.
Verify one start across matching retries.
Reject changed requests and unknown reservations.
Check both decisions with Kani and repeat the race with the database.
