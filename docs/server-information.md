# Server information

Configure a [management account](phone-settings.md#turn-on-management) and use `rusterisk-cli status` to read the version and startup time.
The `ping` command checks both values before printing `pong`.
A read-only account can run both commands.

The authenticated `GET /rusterisk/diagnostics/runtime` response includes `version`, `startup_time`, `call_slots`, `control`, `signaling` and `media`.
The `storage` field reports recording capacity and failures when storage is available.
The startup time remains the same across configuration reloads.
The [Rust client](rust-sdk.md) exposes the response through `Client::observe_runtime`.
A missing measurement has a different meaning from a measured zero.

Use `rusterisk-cli doctor runtime` to inspect active call slots, slots waiting for cleanup, the limit, and refusals.
Use `rusterisk-cli doctor storage` to inspect recording capacity.
For a single caller, follow the [route diagnosis](server-distribution.md#diagnose-a-missed-call-and-restore-the-route).
