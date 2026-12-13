---
date: 2026-12-12
status: proposed
---

# Prove phone transitions from valid states

## Context

The [bounded Kani checks](verify-call-ownership-in-bounded-kani-containers.md) cover the wake of a ringing group.
An answer can race with another answer, cancellation, or expiry.
Short traces miss most sets of pending phones.

## Decision

Extend the required harnesses beyond the original twenty-five.
Check initialization and one production step from every state admitted by each stated invariant.
For example, a dialing group owns a nonempty subset of its configured phones.
A connected group owns its winner and an ended group owns none.
Check the returned effects and the resulting state.

Require explicit [unwinding bounds](https://model-checking.github.io/kani/tutorial-loop-unwinding.html) and reachable [cover properties](https://model-checking.github.io/kani/verification-results.html).
Preserve the solver, resource limits, and existing trace checks.

## Alternatives

Longer symbolic traces exercise concrete histories.
Their cost grows with independent events and they still stop at the selected length.

## Consequences

Generators must cover every reachable state.
Revisit invariants when events, capacity, or state representations change.
Keep network timing, received audio, and persistence in integration tests.

## Confirmation

Reject missing harnesses, omitted cover goals, and incomplete verifier results.
Run the complete bounded check and exercise competing answers on the packaged server.
