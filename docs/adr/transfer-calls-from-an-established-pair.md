---
date: 2026-12-13
status: proposed
---

# Transfer calls from an established pair

## Context

An [attended transfer](require-dialog-replacement-authority-before-joining-calls.md) retires both dialing groups.
A [later transfer](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.6) from either remaining phone fails if lookup requires a dialing group.

## Decision

Accept a connected dialing group or a pair that owns its bridge.
Check the authority, bridge and both participant generations before detaching the phones.
Preserve the order of the two calls.
Retire the old bridge once.
Use the existing [transfer decision](keep-transfer-progress-independent-of-call-teardown.md) to restore both live participants on a fresh bridge after [failure](https://www.rfc-editor.org/rfc/rfc5589.html#section-6.3).
Keep the original call ID.

## Alternatives

Recreating a dialing group assigns a dialing history to phones that never called each other.
Rejecting the request prevents a second desk from forwarding the caller.

## Consequences

Recovery must remember how the server connected the phones.
Revisit the representation before supporting bridges with more than two participants.

## Confirmation

Reject stale and ambiguous membership without disturbing either phone.
Check successful and failed transfers after consultation, including fresh audio in both directions and resource release.
Prove that retiring a prior bridge leaves the restored pair intact.
