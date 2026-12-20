---
date: 2026-12-20
status: proposed
---

# Drive whole calls between engines through a faulty network

## Context

A wildcard Contact address ended every answered call after 32 seconds.
The [fuzz targets](fuzz-input-parsers-with-source-bound-bounded-targets.md) read single messages, so none of them places a call.

## Decision

Connect one server engine and two phone engines through a simulated network in a fuzz target.
Phones send each request to its Request-URI, as [RFC 3261](https://www.rfc-editor.org/rfc/rfc3261#section-12.2.1.1) requires.
Each input byte selects a call operation, a wait, or a packet to lose, repeat, reorder, or damage.
Messages must name only reachable addresses.
Afterward every host must release its calls, and new calls must outlast every timer.

## Alternatives

Socket tests cover the adapters, but real timers make long calls slow.
A model checker needs a separate model.

## Consequences

The phones share the production engine, so a defect that both sides accept can pass.
The independent address reader and the Asterisk comparisons narrow this gap.
Reconsider when an independent phone can run inside the harness.

## Confirmation

Planted wildcard and unreachable Contact addresses fail the run.
The first runs exposed a lost ringing report.
