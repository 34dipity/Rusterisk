---
date: 2026-12-13
status: proposed
---

# Start the ring timeout when the fallback becomes due

## Context

[Settings publication](prepare-settings-before-serialized-publication.md) can delay invitations after an app loses its chance to choose a destination.
Starting a fresh timeout after publication extends the caller's wait.

## Decision

Use the earlier of the app deadline and the first observed disconnection.
Keep the instant with the [queued fallback](keep-the-fallback-until-its-phones-can-ring.md) until dispatch or cancellation.
Report [routing](report-routing-before-the-phones-ring.md) and the configured number while publication delays dispatch.
Check each pending app deadline during publication.
Wait for publication to finish before sending invitations.

Give [forwarding](wait-for-media-release-before-forwarding-calls.md) the original instant and the current time.
Dispatch consumes the queued decision once.

## Alternatives

Starting the timeout when the phones ring would give the group more time to answer.
Delays from publication and slot release would then add up.

## Consequences

A group can have less time to answer.
If the entire interval elapses before dispatch, the attempt ends with congestion.
Revisit the decision if a site needs the full interval to answer.

## Confirmation

Check the first decision time and single dispatch in [Kani](../../crates/core/src/proofs/forwarding.rs).
Test a silent app, a reconnect, and a hangup during [publication](../../crates/server/src/runner/reload/source_tests.rs).
