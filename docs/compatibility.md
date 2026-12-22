# Phone behavior and compatibility

Rusterisk routes calls by number.
Asterisk 22.9.0 serves as a reference for [phone behavior](reference-comparisons.md).
The [protocol guide](protocol-requirements.md) explains which rules govern each endpoint and where Rusterisk makes a local choice.
The [proposed contract](adr/route-phone-calls-without-an-application.md) replaces the former control interface and configuration language.
A comparison covers the specified test phones, signaling, audio, and call sequence.
It makes no general claim about a commercial handset, provider, or gateway.

## Calls between phones

With the [phone settings](phone-settings.md), extensions register over the User Datagram Protocol (UDP) using the Session Initiation Protocol (SIP).
The default listener is `127.0.0.1:5060`.
The server checks the credentials on registration and on initial calls.
The [authenticated identity](inbound-sip-authentication.md) selects the source for routing independently of the displayed caller number.
Each extension has one live registration.
The server saves a UDP registration before it answers `200`, and the phone stays reachable after a restart.
If the server can't save the change, the phone receives `500` and keeps its earlier registration.
A phone on another transport registers again after a restart.
A phone with a changed extension name, `username`, or `password` also registers again.
Expiry changes where a future call can go without ending a current conversation.

Phones can dial an extension or ring group directly.
Incoming calls from a trunk require an explicit route to a local number.
Outgoing calls through a trunk require a route for the calling extension and the exact number dialed.
The [office example](../examples/office/rusterisk.toml) rings two phones at once and forwards busy and unanswered calls to a third phone.
Only numbers assigned to an app can wait for a destination choice.

## Speech, hold, and transfer

The supplied phone settings offer G.711 μ-law and A-law with [telephone events](https://www.rfc-editor.org/rfc/rfc4733.html).
The [browser example](browser-calls.md) uses SIP over WebSocket, G.711 μ-law, and encrypted media.
The media library also tests Opus and packet durations independently of the phone settings.
A successful call request and a phone answer each precede the check for received audio.

The server accepts direction changes for hold and resume while preserving the negotiated media address, port, and payload mappings.
Unsupported changes return `488` and preserve the previous session.
The [transfer tests](blind-transfer.md) check speech in both directions after a direct or attended transfer.
Recovery requires both original dialogs to remain open.
The Rusterisk tests also check fresh speech after a busy target, an unanswered transfer, and a cancelled consultation.

## Apps and management

Use the [call API](call-api.md) to choose a destination, place a call, or follow a conversation across transfers.
An app needs separate permission for recording, playback, and keypad events.
Management credentials grant access to [server information](server-information.md), diagnostics, and history.
The authenticated `GET /rusterisk/capabilities` response names the reference version and the compared phone paths in `verified_call_paths`.
The `call_verified` field remains false for individual API operations.
The reference tests compare phone behavior independently of the API.

## Move from an earlier installation

Back up the stopped server and all recording writers before changing the data directory.
Recreate the numbers in `rusterisk.toml` and use `--check-config --explain` before startup.
The server no longer reads Asterisk configuration files or executes dialplan instructions.
Replace clients of the Asterisk REST Interface (ARI) and Stasis with the [Rust client](rust-client.md) or the HTTP call API.
Older clients and settings are incompatible.

Database version 6 records reservations for calls placed by apps.
Version 7 adds a [phone realm](inbound-sip-authentication.md) that stays with the database.
Restoring a backup restores the same realm.
Version 8 stores [phone registrations](adr/keep-phone-registrations-across-restarts.md) with their expiry.
Asterisk 22.9.0 also keeps the contacts that can survive a restart.
Use a separate database for each independent phone system.
Startup marks active calls from a previous run as interrupted and [recovers unfinished recordings](recording-recovery.md).
Use a fresh copy of the [stopped backup](server-distribution.md#upgrade-or-restore-a-backup) to roll back.

Voicemail, automated menus, queues and conferences remain outside the phone contract.
