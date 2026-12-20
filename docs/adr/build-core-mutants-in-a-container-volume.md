---
date: 2026-12-13
status: proposed
---

# Build core mutants in a container volume

## Context

The [mutation check](check-core-tests-and-mutants-in-bounded-containers.md) rebuilds 28 integration test targets for each viable mutant.
Two builds of changes to `DestinationWait::wake_for_stream` reached the 60-second limit with a host directory for temporary files and build outputs.
An isolated run with temporary files inside the container caught both changes in eight seconds including the baseline.

## Decision

Give the [mutation phase](../../xtask/src/core_assurance.rs) a fresh [anonymous volume](https://docs.docker.com/engine/storage/volumes/#named-and-anonymous-volumes) at `/var/tmp`.
Every user can write there.
Put temporary copies in `/var/tmp` and Cargo outputs in `/var/tmp/target`.
Keep the source read-only and the reports under `/state/results`.
Keep the inventory, worker count, compiler settings, and deadlines.
Remove the volume on normal exit and [after interruption](https://docs.docker.com/reference/cli/docker/container/rm/).

## Alternatives

A longer timeout increases machine use.
A memory-backed directory competes with the compiler for 2 GiB of memory.

## Consequences

Builds consume Docker storage.
Miri and the two field checks still share files across their own build and test phases.
Review the storage choice if builds reach the timeout again.

## Confirmation

Check the mount, environment, and cleanup commands for each phase.
Require the same mutation inventory and successful detection in every declared scope.
Check that the volume disappears after a complete run.
