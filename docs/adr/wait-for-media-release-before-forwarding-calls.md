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

Keep one forward and the caller's starting settings while free and retiring slots can fit the group.
Count the wait in the destination's ring timeout.
Recheck on release or expiry.
Wait for [ordinary queue space](reserve-terminal-cleanup-behind-each-turns-effects.md) for all invitations.
Consume the pending forward before ringing.
Ending the caller drops the pending request.

## Alternatives

Reusing a slot before release can mix call generations.
Waiting for active calls to end would delay callers with no known release in progress.

## Consequences

A slow release shortens the ringing time.
Congestion ends the attempt or restores a transfer pair.
Reconsider if administrators need a separate waiting interval.

## Confirmation

Check slot counts, queue space, and expiry with Kani.
Exercise busy phones, no answer, cancellation, delayed release, and transfer recovery.
Reject stale releases and repeated invitations.
