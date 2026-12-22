# Verify call control

Run the [fast checks](../CONTRIBUTING.md) before the container checks.
Inspect each dry run and start one job at a time.
Use the image ID from the local build for both the preview and the run.
Use a Docker Engine that runs as root.
Each container then runs as the user who owns its result directory.

## Check the core with Kani

```sh
mise x -- just core-proofs-build --dry-run
mise x -- just core-proofs-build --run
proof_image="$(mise x -- docker image inspect rusterisk-core-proofs:kani-0.68.0-1bf25ce3 --format '{{.Id}}')"
mise x -- just core-proofs --dry-run --image "$proof_image"
mise x -- just core-proofs --run --image "$proof_image"
```

The [runner](../xtask/src/core_proofs/runner.rs) checks ownership, [full tone commands](adr/check-full-tone-commands-in-a-separate-kani-run.md), slot reuse, [media tasks](adr/check-media-tasks-in-a-separate-kani-run.md), and phone behavior in sequence.
The five runs use one snapshot of the production core and [share a 900-second deadline](adr/share-the-kani-deadline-across-proof-runs.md).
The preview shows the limits of 510 seconds and 2 GiB of memory per run.
At launch the runner limits the allowance to the remaining whole seconds and reserves 20 seconds for shutdown.
Each harness has 120 seconds.
Kani [checks up to two harnesses at a time](adr/limit-parallel-kani-checks-to-ownership-and-phone-calls.md) in the ownership and phone runs.
The tone, slot, and media runs check one harness at a time.
A complete check needs all five reports and every registered cover goal.
The runner compares each goal with the [expression at its position in the captured harness](adr/match-kani-conditions-to-the-verified-source.md).
Two goals in one harness must occupy different positions.

The media run checks the recording and playback histories before the five checks over eight slots.
Running playback last exhausted the 2 GiB memory allowance.
The pinned verifier reads the [harnesses](../crates/core/src/proofs/media.rs) in reverse definition order.
Check the order again when changing Kani.

The [call and settings slot checks](adr/check-call-and-settings-slots-with-minisat.md) use MiniSat in C Bounded Model Checker (CBMC) 6.11.0.
The same run checks that a late tone completion leaves a [reused tone slot](../crates/core/src/proofs/digits.rs) intact.
The other four runs use Kissat 4.0.1.
The runner checks the compiler revision and the solver for each group.
Kani reports a null solver version for MiniSat because the solver runs inside CBMC.
A missing version field invalidates the report.
The [reader](../xtask/src/release_check/proofs/native.rs) checks the saved solver and worker count for each run.
Repeat a saved check if a report or setting differs or is missing.
For example, the reader rejects a saved check that still groups the full commands with ownership.

The [source check](../xtask/src/core_proofs/capture/production.rs) rejects unsupported references to `kani` in the production core before starting a container.
For a [method shared by unit tests and Kani](../crates/core/src/digit_admission.rs), put `#[cfg(any(test, kani))]` on the `pub(crate) const fn` method.
Keep the enclosing `impl` available in every build.
The diagnostic identifies the token by [path, line, and column](https://rustc-dev-guide.rust-lang.org/diagnostics.html).
The runner adds one to the parser's [column number](https://docs.rs/proc-macro2/1.0.107/proc_macro2/struct.LineColumn.html#structfield.column) so both lines and columns start at one.

Include at least one [direct assertion](adr/require-an-assertion-from-each-proof.md) in each harness.
Use `assert!(condition)` with a nonliteral expression and no custom message.
Kani must report one success for [each direct assertion](adr/match-every-direct-assertion-in-a-kani-harness.md).
The harness name, file, line, column, and Rust expression must match the captured source.
Duplicate positions, missing assertions, and assertions left over from an earlier run invalidate the report.
The runner excludes overflow checks and comparisons attributed to the standard library from the count of direct assertions.
Keep other comparisons and bounds checks in place.

Add assertions to the [harnesses](../crates/core/src/proofs.rs) and register the name and number of cover goals in [the proof plan](../xtask/src/core_proofs.rs).
Give each goal a distinct condition within its harness.
The source check rejects Boolean literals and repeated conditions even when the labels differ.
Check that each goal reaches a meaningful case.
For example, a failed transfer can restore a pair whose generation numbers run in descending order.
An unreachable goal leaves the check incomplete even if every assertion passed.

### App decisions and forwarding

The [call reservation checks](../crates/core/src/proofs/origination.rs) represent the app, call ID, source, and number with independent 64-bit values.
Only equality matters to the [decision](../crates/core/src/origin_admission.rs).
A matching pending request can dial.
Once a call starts, a matching request returns its result.
An existing reservation with no recorded request prevents another call.

The dispatch proof varies the prepared request, the request that reaches call control, and the recorded request independently.
It checks both storage results for each of the four call records.
A [hangup before dispatch](adr/cancel-prepared-calls-before-dialing.md) or a mismatch in any of the four fields prevents both dialing and replay.
The proof takes cancellation and the database result as inputs.
The [runner](../crates/server/src/runner/applications.rs) treats a missing preparation or a receiver from a [different channel](https://docs.rs/tokio/latest/tokio/sync/watch/struct.Receiver.html#method.same_channel) as cancellation.
The [server tests](../crates/server/src/runner/turn_capacity_tests.rs) exercise actual storage and a competing incoming call.
The [retry tests](../crates/server/src/runner/applications/origin_tests.rs) cover delivery, cancellation at full capacity, receipts from a different runner, and cache eviction.

The retry proof assumes that storage reports one new reservation and one existing reservation for a single app and call ID.
It checks both delivery orders, a changed request, a capacity delay, eviction, and hangup before or between replies.
After one successful start, the second decision can replay the result or reject the request.
Database uniqueness remains an assumption.

The [fallback checks](../crates/core/src/proofs/forwarding.rs) follow two offers on one app stream.
Each offer has its own start time and timeout.
The stream can close after the first check.
Any open choice then needs an immediate decision.
The proof compares both orders of the two wake requests and checks the earliest deadline.
A queued decision waits for [settings publication](adr/start-the-ring-timeout-when-the-fallback-becomes-due.md) without requesting another turn.
The [stream tests](../crates/server/src/runner/app_tests/stream_loss.rs) fill the queue so that updating one call closes the stream for both.

The [stream closure rule](../crates/core/src/destination_wait.rs) compares the app on an offer with the app that lost its stream.
Only equality matters, so the proof represents the names with independent 64-bit values.
The proof checks two closures followed by a reconnect.
Only the first matching closure can queue a pending offer.
The server tests use separate streams and app names.

Reading the fallback time leaves the offer intact.
The server can take the original time once.
The checks vary the time of the first disconnection, the app deadline, a reconnect, and cancellation.
The [call tests](../crates/server/src/runner/app_tests.rs) read the destination before, at, and after the deadline.
The [server tests](../crates/server/src/runner/reload/source_tests.rs) check updates and snapshots during publication.

The [forwarding checks](../crates/core/src/proofs/forwarding.rs) keep the original ring deadline through two attempts.
They vary the start time, timeout, group size, free slots, retiring slots, and space for invitations.
A group can start only if all phones fit before expiry.
The first check compares the slot calculation with addition in a wider integer type.
The second models a late app choice while an entire group waits for publication and slot release.
It follows the admitted group through an answer and cancellation.
On cancellation, the checks account for each phone exactly once across the answer and cleanup.
The [turn tests](../crates/server/src/runner/turn_capacity_tests.rs) check the server's actual queue limits.

The answer proof admits groups of one to sixteen phones.
Two phones can answer at the same time.
One phone can send both replies.
An answer at the deadline loses to expiry.
A later reply leaves the winner or the completed call unchanged.

The failure proof starts with two phones.
One fails before the deadline and sends a late answer.
When the second phone also fails, expiry or failure advances the call exactly once unless the caller has hung up.
The proof supplies a distinct token for the next attempt.
The next group rejects both replies from the previous attempt.

### Protocol decisions

The [protocol guide](protocol-requirements.md) sets out the endpoint and message conditions for each decision.
Kani checks the production core once an adapter has identified the request, matched the dialog, and supplied the inputs.
The [wire tests](../crates/sip/tests/identity/invite_progress.rs) check message types, branch selection, and the bytes a phone receives.

The [invitation proof](../crates/core/src/proofs/calls.rs) starts in any of five progress states.
It supplies a cancellation or an arbitrary 16-bit code and repeats the input at a second clock value.
Only the first eligible `180` can announce ringing.
A pending cancellation waits for a provisional response.
Sending the cancellation starts a 32-second wait that saturates at the largest clock value.

The [direction proofs](../crates/core/src/proofs/audio.rs) compare all offer and answer pairs with the permitted choices for a unicast stream.
The proofs check each pair again with the roles reversed.
Both orders are valid exactly when the answer is the full reciprocal of the offer.
For example, a bidirectional offer permits an inactive answer, while an inactive offer requires an inactive answer.
They vary local audio restrictions and check the effect of a later offer.
A reciprocal answer permits a peer to resume.
A stricter answer limits the directions the peer can restore.

The [transfer proofs](../crates/core/src/proofs/transfer.rs) vary the progress event, notification choice, and point of completion.
They use arbitrary 16-bit values for failure information and check that a refusal or report carries the original value.
The admission proof varies the receipt and observation times across the entire 64-bit clock range.
A deadline that would overflow prevents admission.
The reply schedule distinguishes the first provisional response from the final deadline.

The subscription checks vary the start time and duration.
One check attempts a refresh after an optional ringing report.
Another selects a report at or after an earlier observation and checks the earliest wake time.
Expiry takes precedence over a late result and a live final result takes precedence over queued ringing.
The checks cover individual decisions and short histories.
Network delivery and audible speech need [separate comparisons](reference-comparisons.md).

### Calls and transfers

The [lifecycle proof](../crates/core/src/proofs/calls.rs) checks both call constructors.
It then examines every combination of fields allowed by the call invariant.
For example, only answered calls may belong to a bridge.
Each signaling event and each accepted control preserves the invariant and the call generation.
An ended call stays unchanged.
The base case and the single step extend by induction to any finite sequence of the modeled operations on one call.

The [terminal proof](adr/separate-terminal-prefix-from-closure-proofs.md) checks four arbitrary operations before a terminal event or four after it.
Both cases use one loop.
The first case includes a held call with inactive media and a bridged call with a claimed connection and connected media.
The second includes a timeout on a send-only call and compares the whole call after every operation.
Both cases check each released resource in the harness and compare the peer direction with its value before release.

The transfer checks examine histories with two or four calls.
The [connection check](../crates/core/src/proofs/calls.rs) varies two call generations, their media states, and the expected bridge.
It compares both call orders with the [connection rule](adr/check-both-phones-on-the-current-bridge.md).
It then moves the connected phones in turn.
Moving both phones to a different bridge leaves the original bridge disconnected.
The server tests cover [dialed calls](../crates/server/src/control/attended_tests/handoff.rs) and [transferred pairs](../crates/server/src/control/call_pairs/tests.rs).

The [transfer checks](../crates/core/src/proofs/transfer.rs) compare the reasons for rejecting a transfer with the requirements for sharing a bridge.
Either phone can be on hold during a failed transfer.
The proof varies the negotiated media direction while the phones have no bridge.
Resuming the call preserves each phone's local audio restrictions and applies the negotiated direction.

The attended transfer proof uses two original bridges, one replacement bridge, and a fourth bridge for a possible later move.
It varies all four call generations and which surviving phone ends the call.
The two retired phones leave the replacement pair intact.
After a move, ending the original pair releases the bridge and leaves the surviving call alone.

The [handoff proof](../crates/core/src/proofs/calls.rs) models each phone with two independent 64-bit values for its name and channel generation.
The [call binding](../crates/core/src/call_binding.rs) compares the entire key for equality.
The proof checks a handoff, a second request, and an optional rollback.
It varies the three [media settings](adr/keep-app-media-settings-through-call-handoffs.md) and checks the original recipient of an admitted recording.
The [server tests](../crates/server/src/runner/app_tests/media_settings.rs) check all eight combinations with actual phone settings.
The [transfer test](../crates/server/tests/sip_transfer/recording_handoff.rs) reloads settings before a consultation and checks the recording request after a second transfer.

### Media and phone commands

The [media checks](../crates/core/src/proofs/media.rs) vary all eight slots on one channel.
The earliest queued sound can start when no sound is playing or paused on the channel.
A recording can run alongside playback.
One goal models the full queue after the ninth sound takes the first sound's slot.
The second sound must still play next.

The reservation check uses positive task numbers up to the last number issued.
It calculates the next number in a wider integer type.
A full queue, an exhausted counter, or a second recording leaves every slot unchanged.
The completion check assumes that at most one slot has the requested token.
It follows a duplicate completion with cancellation of the remaining tasks.
Reservation, start, pause, resume, and completion preserve the open channel generation.
Cancellation closes the queue to new work.

The transition checks inspect an arbitrary slot after each operation.
The inputs include some arrangements that a real channel can't reach.
The [queue test](../crates/core/src/media_tasks.rs) compares a reconstructed queue with a live queue after a pause and slot reuse.
The [phone test](../crates/server/tests/sip_call/phone_media.rs) checks the sounds that arrive over the network.

The [recording proof](../crates/core/src/proofs/recording.rs) starts in each of the five [session states](../crates/core/src/recording_session.rs).
It checks admission, refusal, saving, cancellation, and phone release from each state.
A separate goal tests whether each of the 25 combinations is reachable.
The proof checks whether the result identifies the original channel generation.
The [server tests](../crates/server/src/runner/app_tests/recording_results.rs) check delivery after a transfer and rejection of duplicate results.

The [silence check](../crates/core/src/proofs/recording.rs) inserts a speech frame between two intervals of silence.
An empty frame preserves the interval.
A nonempty frame resets the interval until the silence limit expires.
The proof checks how much audio to trim while preserving up to 200 milliseconds of silence.
It also checks the sample counter at its upper limit.

The [phone command proofs](../crates/core/src/proofs/digits.rs) check the first tone deadline and a retry after clock overflow.
Rejected commands leave the pending tones and the next token intact.
For an empty outbox the proof starts with an arbitrary count of completed commands.
Sending one supported digit and completing the command returns the outbox to the empty state with the next count.
After the last command finishes, the outbox still rejects further commands.
The [unit test](../crates/core/src/digit_admission.rs) compares the reconstructed empty state with up to sixteen actual completions.

### Slot reuse and verification limits

The [call slot checks](../crates/core/src/proofs/slots.rs) vary both the retiring and competing generations across all 64 slots.
A separate history uses two slots with overlapping cleanup.
It checks both orders of media release and delivers a stale notice after reuse.

The [reload check](../crates/core/src/proofs/settings.rs) starts with a single published generation in slot zero.
A call retains the starting settings while a replacement awaits publication.
Cancellation consumes the candidate number.
The proof checks retries with and without a live call.
A stale candidate stays invalid even at the last generation.

Each result covers the modeled states and the stated loop bounds.
The [phone command checks](adr/check-every-key-in-a-phone-command.md) use an unwinding bound of 33 for 32 keys and the loop exit.
The [settings table check](../crates/core/src/proofs/settings.rs) uses an unwinding bound of 66 for 65 slots and the loop exit.
Each slot selection starts with an independent symbolic byte.
Values from 0 through 64 select the corresponding slot.
Larger values also select slot 64.
The lookup check still probes the full range of `usize`, including invalid indices.
A timeout or a missing verifier result leaves the check incomplete.
Use [received audio tests](reference-comparisons.md) for the behavior of the network and media adapters.

## Exercise the integration tests

```sh
mise x -- just verification-build --dry-run
mise x -- just verification-build --run
test_image="$(mise x -- docker image inspect rusterisk-input-verification:rust-1.100.0 --format '{{.Id}}')"
mise x -- just core-miri --dry-run --image "$test_image"
mise x -- just core-miri --run --image "$test_image"
mise x -- just core-mutation --dry-run --image "$test_image"
mise x -- just core-mutation --run --image "$test_image"
```

Miri must run every integration test in the [assurance manifest](../crates/core/assurance/Cargo.toml).
The mutation check changes selected decisions in an isolated copy of the same core.
Repeated builds use an [anonymous volume](adr/build-core-mutants-in-a-container-volume.md) for temporary copies and Cargo output.
Docker removes the volume on exit.
The runner requests its removal after an interruption.
Every [required behavior](../xtask/src/core_assurance/mutation.rs) needs a change that builds and causes a test to fail.
The inventory distinguishes invitation progress, peer audio permissions, transfer request deadlines, and transfer notification timing.
A detected change in one group covers only that group.

A build failure earns no credit.
A missed change or a timeout leaves the check incomplete.

The pinned [cargo-mutants 27.1.0](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/visit.rs#L663-L710) can generate a field deletion for a struct update outside the [name filter](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/book/src/filter_mutants.md).
The runner rejects mutations outside the selected functions.
The [outbox fixture](../crates/core/src/digit_admission.rs) assigns the counter directly to keep the fixture out of the production inventory.
The unit test compares the counter with completed commands.

## Change settings, address, and media decisions

```sh
mise x -- just decision-mutation --dry-run --image "$test_image"
mise x -- just decision-mutation --run --image "$test_image"
```

A [second campaign](adr/change-settings-and-address-decisions-in-their-own-campaign.md) changes every decision in the settings and media crates and in the signaling files that choose an address.
Each part first passes the unchanged tests and then runs its share of the changes in a fresh container.
Run the campaign on code that you trust, because build scripts and tests can write to the same results.
The campaign refuses a change that no test notices, unless the [scope](../xtask/src/decision_mutation/scope.rs) records why the change is harmless.
The scope also names every file that stays outside the campaign with the reason.
Those files can still hold changes that no test notices.
The [release check](releasing.md#verify-a-candidate) keeps the reports of a complete campaign and judges them again for the exact candidate source and image.
It refuses a candidate whose scope file differs from the scope in the running tool.
