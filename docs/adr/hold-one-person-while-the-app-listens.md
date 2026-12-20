---
date: 2026-12-20
status: proposed
---

# Hold one person while the app listens

## Context

A browser page that controls a call through an app needs a hold button.
A phone can hold a call itself, but the page has no phone.

## Decision

Let an app with media access hold either person and name a sound.
Close the conversation for the held person in both directions, and repeat the sound until `resume`.
Require an open event stream.
End the hold when the stream closes, when a phone transfers the call, or when the call ends.
Accept a repeated request without another change.

## Alternatives

A server-wide music setting would give every app the same sound.
A hold without an event stream would leave a person waiting after the app stops.

## Consequences

A short network failure of the app ends the hold early.
A missing or empty sound file makes the hold silent.
Reconsider if an app needs to hold a call across its own restart.

## Confirmation

Check the received audio of both phones during a hold, after `resume`, and after the stream closes.
Check that transfers, hangups, and repeated requests leave no sound behind.
