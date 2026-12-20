---
date: 2026-12-20
status: proposed
---

# Send calls that share a prefix to one trunk

## Context

[Phone routing](route-phone-calls-without-an-application.md) sends a call to a trunk only after an exact number match.
A home phone calls numbers that nobody can list in advance.

## Decision

Let a route name a `prefix` and a trunk.
Send the dialed digits unchanged.
Prefer an exact route, then a local number, and then the longest matching prefix.
Accept a prefix only from an extension, and count each pair toward the existing route limit.
Pass on only digits with an optional leading `+`.

## Alternatives

Patterns with wildcards would need their own precedence rules.
A default trunk for every unknown number would also send a mistyped extension outside.

## Consequences

The phone can call every number behind the prefix, including expensive ones.
The settings can't change a number before the trunk receives it.
Reconsider patterns if a trunk needs another number format.

## Confirmation

Test the order of exact, local, and prefix matches in both file orders.
Refuse a trunk as the source, a repeated prefix, and text that isn't a number.
Check calls, transfers, app calls, and the route diagnosis with one prefix.
