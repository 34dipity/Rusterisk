---
date: 2026-12-19
status: proposed
---

# Write only checked addresses into signaling

## Context

[RFC 3261](https://www.rfc-editor.org/rfc/rfc3261.html#section-12.1.1) and [RFC 8866](https://www.rfc-editor.org/rfc/rfc8866.html#section-5.7) make a peer send to the addresses that a message names.
Listening and advertised addresses shared one type, so each caller had to check its own address.
One caller missed the check, and no test, proof, or fuzz target compared outgoing addresses.

## Decision

Pass each local address to the signaling crate as `ReachableAddress`.
Its constructor refuses wildcard addresses, multicast addresses, and port zero.
Reject a raw socket address in a signaling function or field unless its name marks the peer or a listener.
Permit a listener setting there only in a comparison, an assignment to it, or that constructor.

## Alternatives

A check on each outgoing packet covers every writer but reports the defect only during a call.
Tests alone find only the messages that they exercise.

## Consequences

An address can pass these checks and still lead to another host, such as behind address translation.
Reconsider the name rule if it rejects a correct address.

## Confirmation

A test compares each address in the messages of calls, transfers, and registrations for IPv4 and IPv6.
The source policy rejects an unchecked local address in its fixtures.
