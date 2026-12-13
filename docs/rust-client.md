# Place a call from Rust

The [call example](../crates/client/examples/call.rs) rings the source phone before calling the destination.
Use the two registered phones from the [first call](server-distribution.md#make-the-first-call).
Add an app to `config/rusterisk.toml` and replace the password.

```toml
[applications.calls]
password = "<app-password>"
originate_from = ["101"]
destinations = ["102"]
```

Restart the server to start its web listener.
Provide the app password to the example through the `RUSTERISK_PASSWORD` environment variable.
Run the example at the repository root.

```sh
mise x -- cargo run --locked --package rusterisk-client --example call
```

Answer phone 101 and then phone 102.
Listen in both directions.
The example prints the call ID and state changes and requests hangup when you press Ctrl+C.
It ends the call if the event stream closes or the one-hour limit expires.

The default address is `http://127.0.0.1:8088`.
Set `RUSTERISK_URL` and `RUSTERISK_APP` to change the server and account.
Set `RUSTERISK_FROM` and `RUSTERISK_NUMBER` to select another permitted route.
Use a separate [management account](phone-settings.md#turn-on-management) for diagnostics and reloads.

## Handle incoming calls

Open `Client::events` before calling the [delegated number](call-api.md#delegate-an-incoming-number).
Read `CallEvents::next` until the server closes the stream or your task stops.
Use `CallEvent::Incoming` to get the ID and `Client::choose_destination` to select a local number.
Process `CallEvent::Updated` by ID so a transfer keeps the original call in view.
On reconnect, replace the list of active calls with `CallEvent::Snapshot`.
An entry with `CallState::AwaitingDestination` can still need a routing decision.
The server uses the fallback destination once the decision expires.
For `CallState::Routing`, read `destination` to see the chosen number.
Wait for `CallState::Ringing` before reporting that the server has started calling the destination.

Use the [library guide](rust-sdk.md) for the type names and a minimal state query.
The [call API](call-api.md) describes retries, permissions, and media control.
