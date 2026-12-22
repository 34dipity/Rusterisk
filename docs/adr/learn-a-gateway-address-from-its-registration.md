---
date: 2026-12-20
status: proposed
---

# Learn a gateway address from its registration

## Context

A trunk needs a fixed [contact](../static-contact-targets.md), and the server refuses its registration.
An analog gateway can register like a phone and receive its address from a router.
After an address change, outside calls go to the old address.

## Decision

Accept one registration from a trunk without a `contact`.
Use the trunk's `username` as the registration address, and require the trunk's own credentials.
Replace the earlier address when the gateway registers again.
Keep a trunk with a `contact` closed to registrations.
Refuse a provider registration from a trunk without a `contact`.

## Alternatives

A reserved address in the router works without a change, but the server can't detect a missing reservation.
Configuring the gateway as an extension would let it call phones without an incoming route.

## Consequences

The server [keeps a UDP registration](keep-phone-registrations-across-restarts.md) across restarts until it expires.
Other registrations end with their connection.
The gateway password also controls where outside calls go.
Reconsider if one trunk needs more than one gateway.

## Confirmation

Check that a call follows a changed address and fails after the registration expires.
Refuse each login on every other registration address.
