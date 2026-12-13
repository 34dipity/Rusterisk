---
date: 2026-12-13
status: proposed
---

# Match every direct assertion in a Kani harness

## Context

The [source check](match-kani-conditions-to-the-verified-source.md) can accept a report that includes the first assertion and omits a later one.
The [connection claim test](../../xtask/src/core_proofs/runner/tests.rs) reproduces the omission with unchanged cover goals.

## Decision

Require a successful result for each plain `assert!(condition)` in the proof function.
Match each nonliteral expression without a message to its function, file, line, and column.
Keep separate [cover goals](../core-verification.md) for the cases that must occur.

## Alternatives

Counting assertions can miss an exchange of two expressions.
Requiring every check to be reachable would exclude guards for impossible paths.

## Consequences

Use a message on `assert!(false, "reason")` to mark an impossible path.
Kani still checks the guard and assertions in helpers.
The position check excludes comparisons that Rust attributes to the standard library.
Review the rule if Kani changes how it reports assertions.

## Confirmation

Reject a missing or changed second assertion even when the first one matches.
Run all four suites and check that every direct assertion has one matching result.
