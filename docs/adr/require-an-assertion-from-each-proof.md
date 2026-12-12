---
date: 2026-12-13
status: proposed
---

# Require an assertion from each proof

## Context

Kani reports arithmetic checks and explicit assertions in the same category.
Rust can attribute the failure path for `assert_eq!` to the standard library.
A [suite](check-ownership-and-phone-proofs-in-sequence.md) could pass validation even when the report omitted every condition written in a proof.

## Decision

Require each harness to contain a plain `assert!(condition)` with a nonliteral condition.
Require a successful assertion in the [native report](../core-verification.md) that names the harness, its source file, a position, and a condition.
Keep checking every status and every cover goal.

## Alternatives

Counting all successful checks would also count array bounds.
Requiring every assertion to run would rule out checks on paths that must stay unreachable.

## Consequences

Other comparisons can still use `assert_eq!` or `assert_ne!`.
Recheck how Kani records assertions before upgrading the verifier.
Branch coverage still requires separate goals.

## Confirmation

Reject reports with only implicit checks or an assertion from another function.
Run both suites with the pinned image.
