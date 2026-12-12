---
date: 2026-12-13
status: proposed
---

# Check both phones on the current bridge

## Context

A [media event](observe-rtp-at-the-socket-for-each-channel-generation.md) belongs to one call generation.
During a [transfer](transfer-calls-from-an-established-pair.md) a phone can leave a bridge after the server receives media from both phones.

## Decision

Use one decision in the [call core](../../crates/core/src/lib.rs) for dialed and transferred calls.
Report `connected` only for two distinct answered calls on the expected bridge when both have reported media.
Check the bridge generation on each read.
Keep the media observations across hold and resume.

## Alternatives

Checking the two media events alone can report a connection on a retired bridge.
Clearing the observations on every transfer would require another event even when both media sessions continue.

## Consequences

The [call API](../call-api.md) can report `answered` until the new bridge connects the phones.
A connected call can still be on hold.
Revisit the rule before adding conferences.

## Confirmation

Check the decision with Kani for both call orders.
Move either phone away from an active pair and check the resulting state.
Check that each phone hears a fresh signal after the handoff.
