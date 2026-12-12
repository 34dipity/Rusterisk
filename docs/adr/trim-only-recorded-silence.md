---
date: 2026-12-12
status: proposed
---

# Trim only recorded silence

## Context

A paused recording still detects long silent input.
Counting that interval as saved audio can erase earlier speech.
Discarding fractions on every frame can delay the cutoff.

## Decision

Give incoming silence and saved silence distinct counters in the core.
Count samples at the recording rate of 8,000 per second.
Carry fractions across frames.
Start a fresh active interval even after a single paused sample.
The input clock determines when to stop.
Limit trimming to the shorter of the detected interval and the saved silent tail.
Keep up to 200 milliseconds of that tail.

## Alternatives

Stopping the silence clock during a pause would change the cutoff.
A storage limit alone protects the file length but permits removal of earlier speech.

## Consequences

The media adapter classifies and writes frames.
The core determines how many complete milliseconds the [storage worker](order-recording-audio-and-finalization.md) may trim.
Revisit the conversion if the recording rate changes.

## Confirmation

Prove the trim limit across pauses and frame boundaries.
Read the saved samples after a pause, split frames, and a normal recording.
