---
date: 2026-12-13
status: proposed
---

# Match Kani conditions to the verified source

## Context

The [proof check](require-an-assertion-from-each-proof.md) requires a direct assertion and counts the cover goals in each harness.
Changing a condition can leave its line, function, and count intact.
Kani records the expression and the position of each check.

## Decision

Match every reported cover goal to the Rust expression at its position in the captured harness.
Require at least one successful direct assertion from the same harness to match its source expression.
Compare syntax after parsing the expressions.
Check both fresh and [saved reports](publish-reusable-native-check-artifacts-after-cleanup.md).

## Alternatives

Checking positions alone accepts an earlier condition on the same line.
Comparing text would reject line breaks that Kani inserts in long expressions.

## Consequences

Use the [source positions](https://docs.rs/proc-macro2/1.0.107/proc_macro2/struct.Span.html#method.start) from the parser in the verification tool.
Review the matching rules if the parser or Kani changes its output.
A match checks correspondence with the harness.
Review whether the harness states the intended property.

## Confirmation

Reject stale conditions, swapped goals, and misplaced assertions.
Run all harnesses and require every cover goal to match.
