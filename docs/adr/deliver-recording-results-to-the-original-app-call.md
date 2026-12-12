---
date: 2026-12-13
status: proposed
---

# Deliver recording results to the original app call

## Context

A [transfer](transfer-calls-from-an-established-pair.md) can release a bridge and replace the first phone before storage finishes.
The [call ID](../call-api.md) survives the transfer.
Looking up the first phone loses the result.

## Decision

Use the initial channel generation to identify the app call throughout its lifetime.
Keep the channel and [bridge](use-bridge-generations-for-media.md) that began the recording for media cleanup.
Keep the [admission](reply-after-recording-file-admission.md), cancellation, and reporting decisions in the call core.
Check media access before reporting storage results to the matching live app call.

## Alternatives

Moving the media task to the new bridge would change the recording's participants.
Using the public ID alone would mix the namespaces of different apps.

## Consequences

The old bridge stops recording on transfer.
The app can start a separate recording on the current bridge.
A closed call receives no further results.

## Confirmation

Verify admission and cancellation with Kani.
Test delayed and duplicate results after a transfer, a failed transfer, and hangup.
