---
date: 2026-12-12
status: proposed
---

# Verify settings at production capacity

## Context

The [two-slot proofs](separate-finite-capacity-tests-from-symbolic-settings-proofs.md) omit most of the production storage.
The original reference traces use the first two slots.
The server reserves 65 slots for the current settings and generations that calls still use.

## Decision

Compile the same slot array for Kani and the server.
Check lookup and publication with one occupied slot at any index and any nonzero generation.
Keep short [loop bounds](https://model-checking.github.io/kani/tutorial-loop-unwinding.html) for traces that stop at the first or second slot.
Give the saturated publication proof a bound of 66 to examine every slot and exit.
Require every unwinding assertion to pass.
Keep direct tests of every retired slot and the saturated table.

## Alternatives

Two slots reduce the solver's input.
Maintaining a smaller array would keep a second representation of the settings domain.

## Consequences

Each proof runs its selected trace on the production array.
The array size alone establishes no claim about other histories.
Revisit the bounds if a trace needs a longer search.

## Confirmation

Run the settings tests and the complete Kani scope within the existing time and memory limits.
