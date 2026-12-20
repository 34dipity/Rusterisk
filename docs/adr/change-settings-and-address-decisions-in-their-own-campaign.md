---
date: 2026-12-20
status: proposed
---

# Change settings and address decisions in their own campaign

## Context

The [core mutation check](check-core-tests-and-mutants-in-bounded-containers.md) accepts at most 512 changes to named core functions in one container run.
The wildcard Contact was a wrong decision in the signaling crate, outside that check.

## Decision

Run a [second campaign](../../xtask/src/decision_mutation.rs) over whole files of the settings, signaling, and media crates.
Split each group into parts that fit the 900-second container limit.
Pass the unchanged tests before every part.
Require a reason for each file outside the campaign and for each harmless change.
Require the campaign before a release and judge its retained reports again.

## Alternatives

Extra phases in the core check would loosen its function inventory.
A list of selected functions would miss a new function in a selected file.

## Consequences

A complete campaign takes hours of container time.
Unselected files can still hold changes that no test notices.
A release needs the reports of a complete campaign on its exact source and image.

## Confirmation

Refuse missed, unfinished, repeated, and unlisted changes.
Refuse a new source file without a place in the scope.
Run the complete campaign before acceptance.
