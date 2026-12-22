---
date: 2026-12-22
status: proposed
---

# Keep phone registrations across restarts

## Context

[Registrations](apply-registration-bindings-by-address-of-record.md) live in memory.
After a restart, calls fail until phones register again.
[RFC 3261](https://www.rfc-editor.org/rfc/rfc3261.html#section-10.3) requires `500` and no change after a failed commit.
Asterisk 22.9.0 stores [contacts](https://github.com/asterisk/asterisk/blob/22.9.0/res/res_pjsip/location.c) and removes the ones that can't survive a restart.

## Decision

Commit an address's User Datagram Protocol (UDP) contacts to the call database, apply them, and answer `200`.
Answer `500` with `Retry-After` after a failed commit or to a competing update.
Continue other signaling meanwhile.
Store each contact's wall-clock expiry and a digest of its endpoint and credentials.
At startup, discard expired, invalid, and former accounts' contacts, and limit the rest to `maximum_expiration`.

## Alternatives

Answering first is faster, but a crash can restore a removed contact.
Contacts over TCP, TLS, and WebSocket end with their connection.

## Consequences

Each registration waits for one commit.
A slow clock extends a contact up to `maximum_expiration`, and a fast clock drops it.
Older servers can't open the new database.
Reconsider if commits delay registrations on a small device.

## Confirmation

Restart a server and ring a phone that doesn't register again.
Check that expired, removed, and former accounts' contacts stay gone.
Fail a commit and check for `500`.
