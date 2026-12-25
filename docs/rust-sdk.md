# Rust libraries for Rusterisk

Use `rusterisk-client` to connect to a running server.
It provides typed requests, responses, and events for calls and server management.
The client exports the phone call types directly and the full API through `rusterisk_client::api`.
Both `rusterisk-client` and `rusterisk-api` require Rust 1.99 or later.
The dependency-free `rusterisk-core` state machine uses `no_std` and supports Rust 1.89.

## Read a call

Create a client with the name and password of a configured app.
Use a loopback web address on the same computer or HTTPS for a remote server.
Use the call ID from an event or your own origination request.

```rust
use rusterisk_client::{CallId, CallSnapshot, Client, Error};

pub async fn read_call(
    address: &str,
    app: &str,
    password: &str,
    id: String,
) -> Result<CallSnapshot, Error> {
    let client = Client::new(address, app, password)?;
    let id = CallId::try_from(id)?;
    client.call(&id).await
}
```

Use `Client::events` to open a stream and `CallEvents::next` to read one event at a time.
On reconnect, rebuild the active call list from `CallEvent::Snapshot`.
Answer a routing request with `Client::choose_destination`.
To place a call, pass a unique `CallId` and a `CallRequest` to `Client::originate`.
Keep the ID and request unchanged for retries.
Call `Client::end_call` to hang up.
Closing the stream leaves connected calls running.

## Manage the server

Create a separate client with a management username and password.
Keep both sets of credentials out of logs.
Use `Client::observe_runtime` to read the server version, startup time and optional call slot and storage measurements.
Use `Client::call_history(None, None)` for the first 50 calls by descending start time.
Pass the returned `next_cursor` to read the next page.

`Client::reload_configuration` reads the settings from the running server's startup directory.
Supply the current credentials even when the replacement changes the password.
Only `204 No Content` confirms a completed reload.
The request timeout is 35 seconds.
An invalid setting preserves the previous configuration and reports the file, line, and reason.
Existing calls keep their starting settings and listener changes require a restart.
A transport failure leaves the outcome uncertain.

See the [Rusterisk repository](https://github.com/34dipity/Rusterisk) for phone settings, examples, and integration tests.
The packages use `MIT OR Apache-2.0` and include both licenses.
