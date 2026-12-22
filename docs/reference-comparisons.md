# Reference comparisons

The comparison target is [Asterisk 22.9.0](https://github.com/asterisk/asterisk/tree/22.9.0).
The reference image builds the official source archive after checking its published `SHA-256` digest.
The base image, BuildKit image, and direct system packages use fixed versions.
The image stays local.

## Build the reference

Preview the commands before building.

```sh
mise x -- just reference-build
mise x -- just reference-build --run
```

The dedicated builder has two processors, 2 GiB of memory without swap, and a 256-process limit.
The build deadline is 30 minutes, and compilation uses two jobs.
After successful creation, the runner removes the builder after a completed build, failure, or timeout.
The Dockerfile also checks that the installed binary reports `Asterisk 22.9.0`.
The successful local rehearsal used Linux ARM64 through OrbStack on macOS.

## Compare phone calls

Preview and execute the comparison with the built reference image.

```sh
mise x -- just interop --dry-run
mise x -- just interop
```

The reference container uses one processor, 512 MiB of memory without swap, and a 128-process limit.
The runner mounts the root filesystem and configuration without write access.
Temporary runtime directories have bounded memory filesystems.
Docker assigns an unused HTTP port on `127.0.0.1`.
The scenario uses synthetic credentials.
The container stops after ten minutes even if the client runner disappears.
Docker has 90 seconds to start the container and 90 seconds to remove it.
The runner waits up to 90 seconds for the control socket and the `core waitfullybooted` reply under one deadline.
The native build has five minutes and each phone comparison has three minutes.
Use a Docker installation where the host can reach the container directly and the container can resolve `host.docker.internal`.
The runner uses an isolated copy of the settings and removes its container and working files on exit.

## Registration and calls

The runner compares authenticated registration and removal on both servers with [one SIPp scenario](../tests/interop/sipp/registration.xml).
Between registration and removal, SIPp sends a `BYE` for an unknown dialog.
The comparison requires the `481` response recommended by [RFC 3261 section 15.1.2](https://www.rfc-editor.org/rfc/rfc3261.html#section-15.1.2).
SIPp matches the response to the transaction by its Via branch.
The runner requires complete call statistics before starting five received audio comparisons.

The tests use the Session Initiation Protocol over the User Datagram Protocol with digest authentication and G.711 μ-law audio.
The two servers have separate [Rusterisk](../examples/office/rusterisk.toml) and [Asterisk](../tests/interop/asterisk-office/) settings.
The fixtures compare what the phones send and receive.
The [audio check](../crates/server/tests/rtp/received_pcmu.rs) requires six consecutive frames from one source on each phone.
Each frame must contain 160 samples of the expected signal in payload type `0`.
The sequence number must advance by one and the timestamp by 160 between frames.
Both counters can wrap.
The Asterisk control interface configures and cleans up the reference server.

The first pair of [transfer tests](blind-transfer.md) covers direct and attended transfers.
In both tests, Rusterisk answered `REFER` with `200` and included an `id` in the `Event` field of each `NOTIFY`.
Asterisk answered with `202` and omitted the identifier.
The [comparison phone](protocol-requirements.md#transfer-requests) accepts either reply and checks both the transfer result and the received audio.

The remaining three tests cover calls between registered extensions and both directions through a test gateway.
The phones register, call each other by number and check received audio in both directions.
The gateway calls `5550101` to ring Alice and Bob, cancels one call at both desks and calls again to reach each desk in turn.
An answering desk puts the caller on hold and calls an unregistered Charlie at `103`.
Rusterisk returns `603 Decline` and Asterisk returns `404 Not Found` for the consultation.
After the desk resumes the original call, the gateway and desk must both receive changed signals.
Calling `5550100` reaches Charlie when Alice and Bob both report busy.
Dialing `901` from Alice's phone sends `5551200` to the gateway.

## Separate Rusterisk checks

The [three-slot tests](../crates/server/tests/sip_call/office.rs) run with the HTTP service off.
The gateway, Alice, and Bob occupy all three call slots.
Charlie receives a call when both phones report busy or neither answers within 15 seconds.
The tests check received audio in both directions.
They wait for the server to release the calls and bind the signaling port again after shutdown.

The [package trials](server-distribution.md#verify-a-candidate) also cover simultaneous answers, no answer, transfer recovery, registration refresh and a route change during a call.
The app trials cover missed deadlines, repeated commands, permission limits, stream reconnection, digits, playback, and recording.
The [browser campaign](browser-calls.md) checks web phones in a separate environment.
The management endpoint `GET /rusterisk/capabilities` describes the conditions for each reported phone path.
A phone comparison makes no claim about the behavior of an entire API.

## Compare server load

Set `RUSTERISK_BASELINE_SERVER` and `RUSTERISK_CANDIDATE_SERVER` to the absolute paths of the extracted executables.
Both executables must accept the same phone settings and management requests.
Run both in one Linux container with a two-CPU quota, affinity to two processors, and the same bounded temporary filesystem.

```sh
cargo test --locked -p rusterisk-server --test process_recovery compare_five_alternating -- --ignored --nocapture
cargo test --locked -p rusterisk-config --test route_index_cpu -- --ignored --nocapture
cargo test --locked -p rusterisk-server --lib sixty_four_active_rtp_disconnects -- --ignored --nocapture
```

The comparison alternates five fresh processes per build at zero, two, 16, and 64 Real-time Transport Protocol (RTP) legs.
Each phone sends its G.711 signal when the server returns its RTP address and continues while the bridge connects.
The test binds both phones before placing a call.
It measures the time from call setup until the matching signal arrives at each socket with [Linux packet timestamps](https://docs.kernel.org/networking/timestamping.html#so-timestampns-also-so-timestampns-old-and-so-timestampns-new).
Each receiver must hear at least one second of that signal with no gap longer than 150 ms.
The [load check](../crates/server/tests/process_recovery/load/received_audio.rs) tracks one source for each receiver.
It counts only matching frames with advancing sequence numbers and at least 160 new samples per sequence step.
Lost packets can leave a gap within the time limit.
Duplicates and late packets never extend the measured interval.
The test reads the process CPU clock over one second of steady traffic and samples resident memory before hangup and after the server releases its ports.
The candidate median for each measurement must fit within the largest baseline observation at the same load.
The Linux ARM64 package also limits median resident memory before and after hangup to 14.5, 15.5, 16, and 18 MiB at the four loads.
