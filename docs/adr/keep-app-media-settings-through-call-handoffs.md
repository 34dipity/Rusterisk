---
date: 2026-12-13
status: proposed
---

# Keep app media settings through call handoffs

## Context

A consultation can start after a [settings change](retain-call-settings-until-generation-release.md).
A second transfer can move the [app call](route-phone-calls-without-an-application.md) to a phone with newer settings.
When a reload enabled media, checking the survivor and the current settings let the earlier call start recording.

## Decision

Remember the media setting when the app call starts.
Keep the setting and the [original channel generation](deliver-recording-results-to-the-original-app-call.md) together through every handoff.
Grant media access only when the starting setting, the current app setting, and the current phone's settings all permit it.
Apply the rule to commands, keypad events, and recording results.

## Alternatives

Keeping all the initial settings would hold a settings slot after the first phone left.
Checking the initial setting alone would ignore a later withdrawal.

## Consequences

A change that enables media applies to calls that start after the change.
A transfer can restrict access.

## Confirmation

Check handoff and rollback with Kani.
Test all combinations of the three settings.
Reload between calls and try to record after two transfers over the Session Initiation Protocol (SIP).
