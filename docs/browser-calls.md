# Browser calls

Run `rusterisk demo` to [try both phones in two tabs](server-distribution.md#call-between-browser-tabs) without editing settings.

## Run the web client from source

Run the example from the workspace root with the pinned tools.
The [local configuration](../examples/browser/config/) defines two Session Initiation Protocol (SIP) accounts and permits the page origin `http://127.0.0.1:3000`.
The supplied accounts use `test-password` for local development.

Start the Rusterisk server in one terminal.

```sh
mise x -- cargo run --locked --package rusterisk-server --bin rusterisk -- --config-dir examples/browser/config --data-dir .cache/browser-data
```

Start the page server in a second terminal.

```sh
mise x -- just browser-example
```

Open `http://127.0.0.1:3000` in two browser profiles.
Use `ws://127.0.0.1:8088/ws` as the server URL.
Connect one profile with `sip:alice@localhost`, authentication username `alice`, and password `test-password`.
Connect the other profile with `sip:bob@localhost`, username `bob`, and the same password.
Keep the optional network settings as `[]`.
Call `sip:102@localhost` from Alice and select Answer on Bob's page.
Speak from each profile and listen at the opposite receiver.
Select End call, then call `sip:101@localhost` from Bob and answer as Alice.
End call or Disconnect releases the microphone.
Press Ctrl+C in each terminal after the calls.

The browser requests microphone access when you select Call or Answer.
After a refusal, change the browser's microphone permission to permit access, then repeat the action.
Use the audio player's Play control if automatic playback needs another interaction.
[Loopback origins](https://www.w3.org/TR/secure-contexts/#is-origin-trustworthy) support local microphone access.
Remote signaling requires a `wss://` URL and the network settings supplied by the server administrator.
For another local page port, run `mise x -- just browser-example 3001` and change `origins` in `examples/browser/config/rusterisk.toml` to match the exact page origin.
Restart the phone server after changing the listener.

## Configure an encrypted listener

Put `http` and `origins` at the top of `rusterisk.toml` before any table.
For a remote browser, use the server's reachable address, the exact HTTPS page origin, and certificate files for the server name.

```toml
http = "192.0.2.15:8443"
origins = ["https://phone.example.org"]

[https]
certificate = "certificate.pem"
private_key = "private-key.pem"
```

Relative certificate and key paths start in the server's working directory.
Use absolute paths if you start the server from another directory.
Set `webrtc = true` for each web phone.
Use `wss://phone.example.org:8443/ws` if the server certificate and host match the example.
Browser signaling and web requests share the encrypted listener.
The two sample phones call one another directly.

## Put a local proxy in front

A proxy on the server computer can supply the HTTPS address for remote browsers.
Keep the default `http` address and set `sip` to an address that the browsers can reach.

```toml
sip = "192.0.2.15:5060"
origins = ["https://phone.example.org"]
```

Forward `/ws` from the proxy to `127.0.0.1:8088`.
The server then exchanges browser audio at `192.0.2.15`.
With a loopback or unspecified `sip` address, browser audio stays on the server computer.
Permit the User Datagram Protocol (UDP) ports 10000 through 20000 in the firewall for both kinds of phones.

## Verify the browser calls

`mise x -- just browser-check` installs the lockfile, verifies the pinned signaling declarations, checks types and source rules, runs unit tests, and builds the bundle.
The isolated `just browser` campaign drives the browser through actual server requests and compares received tones and stored recording samples.
The campaign uses its own typed control fixture.
For the recording case, the campaign adds a private [app and route](../examples/browser/tests/recording.toml) to the test settings.
The campaign also checks permission recovery, cancellation, keyboard focus, targets, narrow layouts, enlarged text, and spacing.
Failure reports include bounded process and resource diagnostics.
The first call scenario measures elapsed milliseconds from just before Alice selects Call.
Its Playwright attachment records the accepted request to call Bob, both browser answers, and the observed tone at each receiver.

Use the browser image and local Asterisk image ID to run the same scenarios on both servers.
The reference run requires a Unix host with Docker Engine that supports isolated bridge mode.
Use `--dry-run` to inspect the selected images and limits.

```sh
mise x -- just interop browser --run --image "$browser_image" --reference-image "$asterisk_image"
```

The direct calls to `102` and `101` must deliver 660 Hz to Alice and 440 Hz to Bob.
Each browser must release its microphone after hangup.
For a call to `100` on Rusterisk, the test app chooses `102` through the [call API](call-api.md) and requests recording after the answer.
The reference driver uses Asterisk's own control interface.
Both recordings must contain the two signals.
The tests use loopback signaling and gather Asterisk media candidates on the isolated bridge.
The campaign excludes VoiceOver, network address translation, and media relays.

## Compare packaged servers

Pass an inspected Linux server candidate to run each server in its own container with one processor and 512 MiB of memory.
The same browser driver joins each server's isolated network namespace in turn.
Use a Docker Engine with control group version 2.
Select the candidate directory and its matching Linux target.

```sh
mise x -- just interop browser --run --image "$browser_image" \
  --reference-image "$asterisk_image" --server-target aarch64-unknown-linux-gnu \
  --server-candidate "$server_candidate"
```

Repeat the command with `--reference-first` after the candidate path to run Asterisk first.
Use the same images and candidate for both trial orders.

The resource reports record elapsed driver time and the change in the [server container's processor usage counter](https://docs.kernel.org/admin-guide/cgroup-v2.html).
The reports also capture server process resident memory before and after each driver run.
