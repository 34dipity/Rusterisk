# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0](https://github.com/P4suta/Rusterisk/compare/v0.2.0...v0.3.0) - 2026-12-13

### Phone calls

Run `rusterisk demo` to call from phone 101 to phone 102 in two browser tabs.
For a server installation, define [extensions, groups, and outside lines](docs/phone-settings.md) in `rusterisk.toml`.
[Check the routes offline](https://github.com/P4suta/Rusterisk/pull/125) with `rusterisk --check-config --explain` before starting the server.

[Ordinary calls](https://github.com/P4suta/Rusterisk/pull/129) work without a control app.
If a transfer fails and both original call legs remain open, the callers can resume their conversation.
Only calls to numbers assigned to an app wait for a routing decision.
Without a live event stream, the server rings the configured destination immediately.
With a live stream and no reply, the default wait is five seconds.

### Breaking changes and upgrades

Stop the server and all recording writers before [backing up the configuration and data directories](docs/server-distribution.md#upgrade-or-restore-a-backup).
The server no longer reads Asterisk configuration files or executes dialplan instructions.
[Recreate the numbers](docs/compatibility.md#move-from-an-earlier-installation) in `rusterisk.toml` before startup.
Replace clients of the Asterisk REST Interface (ARI) and Stasis with the [call API](docs/call-api.md) or the [Rust client](docs/rust-client.md).

Start the server with a copy of the data and upgrade all writers before they open the migrated directory.
Database version 7 preserves the [phone realm](docs/inbound-sip-authentication.md) across restarts and restores.
Stop the server and all writers again before a rollback.
Run the previous software with fresh copies of both directories from the backup.

### Command-line changes

Use the [command-line client](crates/cli/README.md) from the same release as the server.
Pass an endpoint name to `endpoint` and `watch endpoint`.
Check a route with `doctor extension FROM NUMBER`.
Use `history`, `doctor storage`, and `recordings archive` to [inspect calls and manage saved recordings](https://github.com/P4suta/Rusterisk/pull/122).

In Rust code that uses `rusterisk-cli`, pass one name to `Inspection::Endpoint` and `Watch::Endpoint`.
For `Doctor::Extension`, replace `context` and `extension` with `from` and `number`.
Handle `Doctor::Storage` and `Error::Archive` in exhaustive matches.

## [0.2.0](https://github.com/P4suta/Rusterisk/compare/v0.1.0...v0.2.0) - 2026-11-27

### Calls and upgrades

Each server archive includes `rusterisk` and `rusterisk-cli`.
In the loopback configuration, dial `101` for `alice` or `102` for `bob`.
Extension `100` enters `Stasis(calls)`.
Use `doctor extension` to check a route, `doctor channel` to inspect directional media traffic, and `doctor runtime` to see call slots and capacity refusals.
The authenticated capabilities response lists the phone, trunk, and browser paths verified with Asterisk 22.9.0.

Calls keep their starting routes across configuration reloads.
The recording journal reconciles interrupted operations when the server starts.
Stop the old server and back up the configuration and data directories before opening a schema version 2 database with the new release.
Restore both directories from that backup to return to version 2.

The Rust client requires the matching server release for runtime diagnostics.
Supply `call_slots` when constructing `RuntimeActivity` and handle `Doctor::Runtime` in exhaustive matches on the CLI command.
Open a new call session after `Error::Closed` and retry after capacity becomes available for `Error::Capacity`.
See the [0.2.0 upgrade guide](https://github.com/P4suta/Rusterisk/blob/v0.2.0/docs/compatibility.md#upgrade-clients-and-stored-data) for HTTP 503 handling and database compatibility.

### Added

- *(server)* preserve calls under load and recover interrupted recordings ([#116](https://github.com/P4suta/Rusterisk/pull/116))

### Other

- *(server)* [**breaking**] drive calls by events and deadlines ([#112](https://github.com/P4suta/Rusterisk/pull/112))

## [0.1.0](https://github.com/P4suta/Rusterisk/releases/tag/v0.1.0) - 2026-11-21

### Added

- *(cli)* verify returned audio on a nominated call ([#29](https://github.com/P4suta/Rusterisk/pull/29))
- *(cli)* diagnose dialplan routes and directional traffic ([#27](https://github.com/P4suta/Rusterisk/pull/27))
- *(cli)* follow live call events without taking control ([#23](https://github.com/P4suta/Rusterisk/pull/23))
- *(cli)* select named server profiles ([#20](https://github.com/P4suta/Rusterisk/pull/20))
- *(cli)* inspect endpoints and active call legs ([#18](https://github.com/P4suta/Rusterisk/pull/18))
- *(cli)* provide a standalone remote client ([#9](https://github.com/P4suta/Rusterisk/pull/9))

### Other

- *(release)* verify the standalone client package ([#30](https://github.com/P4suta/Rusterisk/pull/30))
