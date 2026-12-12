---
date: 2026-12-13
status: proposed
---

# Wait for media release before forwarding calls

## Context

Three slots can hold a caller and two phones.
[Busy forwarding](https://www.rfc-editor.org/rfc/rfc5359.html#section-2.8) and [forwarding on no answer](https://www.rfc-editor.org/rfc/rfc5359.html#section-2.9) can need another phone.
[Media retains the slots](hold-call-slots-until-media-releases-them.md) until teardown finishes.
Immediate refusal can disconnect the caller.

## Decision

Keep one pending forward with the caller when the free and retiring slots together can fit the entire destination.
Use the caller's starting settings.
Give the core a single deadline from the destination's ring timeout.
Include the wait in the timeout.
Recheck on release or expiry.
Consume the pending forward before ringing.
Ending the caller drops the pending request.

## Alternatives

Reusing a slot before release can mix call generations.
Waiting for active calls to end would delay callers with no known release in progress.

## Consequences

A slow release shortens the ringing time.
Congestion still ends an ordinary attempt or lets a transfer recover when both phones remain.
Reconsider if administrators need a separate waiting interval.

## Confirmation

Check the slot counts and deadline with Kani.
Exercise busy phones, no answer, cancellation, delayed release, and transfer recovery.
Reject stale releases and repeated invitations.
