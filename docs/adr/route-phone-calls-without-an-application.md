---
date: 2026-12-12
status: proposed
---

# Route phone calls without an app

## Context

A household or small office needs calls to continue when the control service stops.
[Compare declared operations with Asterisk](compare-declared-operations-with-asterisk.md) binds call routing to a configuration language and an app interface.

## Decision

Replace the compatibility contract with number routes in `rusterisk.toml` and a call API.
Use the same bounded call decisions for phone and app requests.
Only an explicitly delegated number waits for a connected app.
Keep the starting settings and call identity through transfer.
Keep the original dialog available for [transfer recovery](https://www.rfc-editor.org/rfc/rfc5589.html#section-6.3) until the target answers or a participant leaves.
Apply [HTTP idempotence](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.2.2) to retries by call identity.

## Alternatives

Keeping the Asterisk REST Interface (ARI) and compiling routes into dialplan instructions would preserve deployed integrations.
It would require two public ways to assign calls and maintain app ownership.

## Consequences

Existing installations must replace their configuration and clients.
Keep Asterisk as a reference for observable phone behavior.
Reconsider if a required phone workflow needs more routing decisions.

## Confirmation

Check received audio after hold, consultation, successful transfer, and recovery.
Check cancellations, retry identity, app deadlines, and authorization with real signaling.
Require ordinary calls to work with the control service off.
