---
date: 2026-12-20
status: proposed
---

# Let an app release calls to the outside line

## Context

[Phone routing](route-phone-calls-without-an-application.md) delegates only calls that can fall back to a local number.
An app that keeps a call history or records calls also needs to see calls from a phone to a trunk.

## Decision

Let a route to a trunk name an app, and use the trunk as the fallback.
Accept the number that the phone dialed as the app's choice without a separate permission.
Refuse every other outside number.
Keep the same deadline and stream rules as other delegated calls.

## Alternatives

An event without a decision would reach the app after the trunk starts to ring.
A permission list of outside numbers can't cover every number behind a prefix.

## Consequences

A connected app that never answers delays each outside call until the deadline.
An app can redirect the phone to a permitted local number.
Reconsider if an app needs to replace the outside number.

## Confirmation

Test the same choice with an exact route and a prefix.
Test an offline app, a missed deadline, and a closed stream.
Refuse another outside number and a late choice.
