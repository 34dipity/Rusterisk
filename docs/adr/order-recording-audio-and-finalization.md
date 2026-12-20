---
date: 2026-11-26
status: proposed
---

# Order recording audio and finalization

## Context

The media worker hands audio to the storage thread without waiting for disk writes.
A recording may finish while disk writes stall and the control queue is full.

## Decision

Send audio, finish, and cancellation messages through one bounded queue in arrival order.
Reserve one terminal message when admitting a recording and limit each recording to one second of outstanding audio.
Move each frame inline and notify storage once for a batch of media writes.
Use a recording generation to reject messages from an earlier use of a name.

## Alternatives

Separate audio and control queues let a busy control queue reject a finish request.
Draining audio before each control request preserves order only after the finish request enters that queue.
Three waiting frames need less memory but lose a recording after a disk pause of 60 ms.

## Consequences

64 recordings can fill the queue with about 6 MB of audio.
Reconsider the allowance if a supported disk pauses longer.

## Confirmation

Stall storage, fill the control queue, send 50 distinct frames, and finish the recording.
Read all samples from the file and check that a stale cancellation preserves the next recording.
