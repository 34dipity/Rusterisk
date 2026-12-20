---
date: 2026-12-20
status: proposed
---

# Keep calls on their recorded route

## Context

A proxy adds Record-Route to stay on the path of a call.
[RFC 3261](https://www.rfc-editor.org/rfc/rfc3261.html#section-12.1.1) requires an answer to repeat each value.
[Later requests](https://www.rfc-editor.org/rfc/rfc3261.html#section-12.2.1.1) carry the same proxies in Route.
The server wrote neither header, so a proxy lost the `ACK` and `BYE`.

## Decision

Store the checked route when a dialog starts, in the order that the server sends it.
Keep the received text of each entry.
Refuse an invitation with an unusable route, and end a started call whose answer names one.
Keep sending to the peer that delivered the call.

## Alternatives

The standard sends to the first address in the route.
That address needs host lookup and lets a caller direct traffic to another machine.
Phones behind address translation also need the delivering peer.

## Consequences

A proxy that receives on another address than its sending address loses later requests.
Every proxy must support loose routing through `lr`.
Reconsider the destination when an installation uses such a proxy.

## Confirmation

Two calls exchange audio through a proxy and end from either side.
The proxy refuses any later server request without its route.
