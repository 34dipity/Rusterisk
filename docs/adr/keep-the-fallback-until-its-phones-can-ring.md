---
date: 2026-12-13
status: proposed
---

# Keep the fallback until its phones can ring

## Context

A [delegated call](../call-api.md) can lose its app while the server has no room for the fallback group.
The app can reconnect before the next control turn.

## Decision

Let the [call core](../../crates/core/src/destination_wait.rs) distinguish a pending choice, a queued fallback, and a completed decision.
Queue the fallback on disconnection or expiry before replacing a stream.
Report an immediate wake while the fallback waits for admission.
Only cancellation can stop the queued fallback.
The server checks the whole group's capacity before taking the decision.

## Alternatives

An idle timer also describes a cancelled call.
Inferring a queued fallback from the timer would require the adapter to track which calls still need invitations.

## Consequences

A reconnect leaves a queued fallback in place.
A live stream replacement keeps the remaining wait.
Revisit the decision if callers can change the fallback during a call.

## Confirmation

Prove that a queued fallback survives repeated checks and permits at most one dispatch.
Test reconnects and cancellation during a settings change.
