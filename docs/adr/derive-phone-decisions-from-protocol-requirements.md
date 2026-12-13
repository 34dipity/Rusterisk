---
date: 2026-12-13
status: proposed
---

# Derive phone decisions from protocol requirements

## Context

The transfer test and server both expected `202`.
[RFC 7647 section 5](https://www.rfc-editor.org/rfc/rfc7647.html#section-5) requires the sender to replace that response with `200` and the receiver to accept both.

## Decision

Identify the endpoint, precondition, and result after checking updates and verified corrections.
Distinguish protocol requirements, local choices, and [reference observations](../reference-comparisons.md).

Keep call decisions in the dependency-free core.
Adapters parse messages, match transactions, and encode replies.
Test competing interpretations on the wire and prove core properties independently.

## Alternatives

Copying Asterisk simplifies comparison but risks preserving superseded behavior.
A separate model covers more scenarios but needs proof of correspondence.

## Consequences

An intentional difference from the reference needs a reason and a test.
Reviewers still need to check source interpretation and message encoding.
Revisit the boundary when the phone contract adds a second media stream or independent transfer dialogs.

## Confirmation

Distinguish the response to a transfer request from progress on its target.
Test a legal restriction of an audio offer and an answer that exceeds the offer.
Check that rejecting an offer preserves the session and that both phones receive audio.
