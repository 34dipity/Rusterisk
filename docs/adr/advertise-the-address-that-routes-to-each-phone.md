---
date: 2026-12-19
status: proposed
---

# Advertise the address that routes to each phone

## Context

[RFC 3261](https://www.rfc-editor.org/rfc/rfc3261.html#section-12.1.1) sends later dialog requests to Contact.
A wildcard listener advertised `0.0.0.0`, so `ACK` and `BYE` never returned and calls ended after 32 seconds.
Registration and audio already query the route to each peer.

## Decision

Write call headers from a type that refuses wildcard addresses, multicast addresses, and port zero.
Keep a specific listening address.
For a wildcard listener, query the route to the phone in the network adapter.
Without a route, refuse new calls and keep serving existing ones.

## Alternatives

Refusing wildcard listeners is simpler but prevents startup until the address exists, such as after a power loss.
An address setting supports address translation but leaves the default broken.

## Consequences

Wildcard listeners query a route for each received signaling packet.
The advertised address can differ from the address that the phone dialed.
Reconsider a setting when an installation needs address translation.

## Confirmation

Tests hang up through the Contact of IPv4 and IPv6 wildcard listeners.
Phones on separate container addresses repeat the hangup.
