# Rusterisk documentation

Run `rusterisk demo` to [call between two browser tabs](server-distribution.md#call-between-browser-tabs).
For desk phones, start with [two extensions](server-distribution.md#make-the-first-call) and add a [ring group or outside line](phone-settings.md) when you need one.
Use the [office example](../examples/office/rusterisk.toml) to try hold, transfer, and forwarding.
The [phone tests](compatibility.md) describe the combinations of signaling and audio under test.

## Run a phone system

Check numbers offline with `rusterisk --check-config --explain`.
For live diagnostics, configure the [management client](../crates/cli/README.md).
Read about [reloading settings](configuration-reload.md) and [recovering recordings](recording-recovery.md) before changing a running server.
The [browser example](browser-calls.md) connects a separate web client.

## Add an app

Use the [call API](call-api.md) to choose who answers a particular number or to place a call.
The [Rust client](rust-client.md) uses the same requests and events.
The [Rust libraries](rust-sdk.md) include the public types and the call state machine.

## Build and verify

The [contributing guide](../CONTRIBUTING.md) covers development builds.
The [reference comparisons](reference-comparisons.md) check phone behavior with Asterisk.
The [release guide](releasing.md) covers version proposals and package verification.
