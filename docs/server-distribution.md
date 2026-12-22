# Rusterisk server packages

Unpack the archive into an empty directory and run the commands from its root.
Unix archives use `tar.gz` and Windows archives use `zip`.
Each archive includes the server, the management client, two phone configurations, and both licenses.

## Call between browser tabs

Run `./bin/rusterisk demo` on Linux or macOS or `.\bin\rusterisk.exe demo` on Windows.
Open the local address in the terminal and select **Open phone 102 in a new tab**.
Keep both tabs open and use headphones.
Select **Call 102** on phone 101 and **Answer** on phone 102.
Give the browser microphone access when prompted.
Select **End call** on either phone.
Press Ctrl+C in the terminal to stop the demo and remove its temporary data.
The demo uses separate settings and passwords for each run.

## Make the first call

Choose a different password for each phone in `config/rusterisk.toml`.
Run both phones on the same computer as the server.
The sample binds to the loopback address and starts without a web server or a call app.

On Linux and macOS, validate the configuration and read the routes before starting the server.

```sh
./bin/rusterisk --check-config --explain --config-dir config
./bin/rusterisk --config-dir config --data-dir data
```

On Windows, run the same commands with the `.exe` extension.

```powershell
.\bin\rusterisk.exe --check-config --explain --config-dir config
.\bin\rusterisk.exe --config-dir config --data-dir data
```

Register two softphones using the Session Initiation Protocol (SIP) over the User Datagram Protocol (UDP) at `127.0.0.1:5060`.
Use `alice` for both the username and authentication name on one phone and `bob` on the other.
Enter the matching passwords and enable G.711 μ-law on both phones.
Dial `102` on Alice's phone, answer on Bob's phone and speak in each direction.
Put the call on hold, resume it, and check both directions again.
Hang up and dial `101` from Bob's phone to reach Alice.

## Try the office numbers

Stop the first server before starting another on the same ports.
In `office/rusterisk.toml`, set separate passwords for `alice`, `bob`, `charlie` and `gateway`.
Check the source and number pairs and the forwarding rules.

```sh
./bin/rusterisk --check-config --explain --config-dir office
./bin/rusterisk --config-dir office --data-dir office-data
```

Register Charlie's phone as `charlie` alongside Alice and Bob.
Call `600` from Charlie's phone.
Both desks ring until one answers, the caller ends the call, or the group timeout expires.
To try a transfer, call Alice at `101` from Charlie's phone.
Use Alice's transfer control to call Bob at `102`.
Consult Bob before completing the transfer or cancel the consultation and resume the original call.
For a direct transfer, transfer to Bob without consulting him.
If Bob declines while Alice and Charlie still have their calls open, resume their conversation.

For outside calls, configure a local test gateway at `127.0.0.1:5070` with the account `gateway`.
Use the same transport and codec as the phones.
Call `5550101` from the gateway.
Both `5550101` and `5550100` call group `600`.
Charlie rings immediately if Alice and Bob are both busy or after 15 seconds if neither answers.
Only Alice can dial `901` to send `5551200` to the gateway.
Check registration and received audio with live calls before directing a real line to a number.

## Diagnose a missed call and restore the route

For optional diagnostics and reloads, add a management account to `office/rusterisk.toml` before starting the office server.
Replace the sample password and keep a copy of the password in a protected file named `operator-password.txt`.

```toml
[management]
username = "operator"
password = "<operator-password>"
```

Save a private copy of the working settings.
Run the live diagnosis after the phones register.

```sh
cp office/rusterisk.toml office-backup.toml
./bin/rusterisk-cli doctor extension gateway 5550101 --server http://127.0.0.1:8088 --username operator --password-stdin < operator-password.txt
```

Check the source and dialed digits if the server finds no route.
For a missing registration, check the phone's server address, username, and password.
For missing speech, run `channels` and then `doctor channel ID` with the same credentials for each call leg.

Keep an answered call to `5550101` open.
In the route for `5550101`, change `destination = "600"` to `destination = "103"`.
Validate and reload the settings.

```sh
./bin/rusterisk --check-config --explain --config-dir office
./bin/rusterisk-cli reload --server http://127.0.0.1:8088 --username operator --password-stdin < operator-password.txt
```

Place another gateway call to `5550101` and answer as Charlie.
Hang up the second call, unregister Charlie, and repeat the diagnosis.
Restore the saved settings and repeat the validation and reload commands.

```sh
cp office-backup.toml office/rusterisk.toml
./bin/rusterisk --check-config --explain --config-dir office
./bin/rusterisk-cli reload --server http://127.0.0.1:8088 --username operator --password-stdin < operator-password.txt
```

Call the number again to reach Alice or Bob.
Check speech in both directions on the original call before hanging up.
For a carrier trial, keep the previous destination available for rollback.

## Upgrade or restore a backup

Stop the server and all standalone recording writers that share the data directory.
Back up the directory selected by `--config-dir` and the entire directory selected by `--data-dir`.
Keep the SQLite database, recording files, and pending recording stages together.
Unpack the new package into a fresh directory.
Copy the backed-up data into the directory.
If the previous installation used Asterisk configuration files, recreate its numbers in `rusterisk.toml` before startup.
Otherwise, copy the backed-up phone settings.
Grant write access to the new data directory only to accounts running upgraded software that you trust to route calls.
An account with write access can change the saved phone and gateway addresses, and the server calls the saved addresses after a restart.
Run legacy writers and less trusted writers under separate accounts and give them separate data directories.
Validate the copied configuration with `--check-config`.
Start the new server with the copied data.
Startup recovers active calls and unfinished recording operations before serving requests.
Phones and gateways stay reachable until their saved UDP registration expires.
Version 0.2.0 and earlier saved no registrations, so after an upgrade from them every phone and gateway must register once more.
Keep the clock accurate, because the server compares the stored expiry with the current time.
An earlier server refuses a database that a later version upgraded.
The first upgrade imports legacy recording stages.
Upgrade every standalone writer before letting it open the migrated directory.
Older writers can leave unfinished recordings outside the recovery journal.
They can also replace published audio without changing its archive generation.
After startup, the server compares published recordings with the catalog in small batches.
To restore a backup, stop the server and all writers, then start the matching server and writers with a fresh copy of both backed-up directories.

## Verify a candidate

Candidate verification checks archive contents and executable headers before native startup and API tests.
Header checks establish the declared format and processor.
The checks follow the [Executable and Linkable Format header](https://gabi.xinuos.com/elf/02-eheader.html), [Mach-O header](https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/loader.h), and [Portable Executable header](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format) definitions.
Native execution and dependency checks establish runtime compatibility for the selected candidate.

Build and inspect a candidate with the maintained distribution commands.

```sh
mise x -- just distribution-server-build aarch64-apple-darwin
mise x -- just distribution-server-check-content <candidate-directory> aarch64-apple-darwin
mise x -- just distribution-server-check-startup <candidate-directory>
```

The startup check selects the host operating system and processor.
It checks version output and the packaged configuration before starting an extracted executable.
On Linux and macOS, it also checks system library resolution before startup.
On Windows, it checks loaded dynamic-link library paths while the extracted executable runs.
For the trial, the runner adds temporary management and app accounts and selects unused ports on loopback.
The runner keeps bounded command logs under `.cache/distributions/server-startup`.
It requires a complete readiness record, graceful shutdown, and both listener ports to become available.
It removes the owned extraction and runtime data after the check.
The software development kit (SDK) check connects an independent client to the packaged server.
Use `--consumer-jobs` to control the Cargo jobs for client preparation.
The default is two jobs.
The release gate uses one Cargo job for the SDK consumer on Windows.

```sh
mise x -- cargo run --locked --target-dir target/xtask --package xtask -- distribution server verify --candidate "$server_candidate" --sdk-candidate "$sdk_candidate" --consumer-jobs 1
```

To test calls with the package, set `RUSTERISK_PACKAGED_ROOT` to the extracted directory.
Set `RUSTERISK_CANDIDATE_SERVER` to the absolute path of the extracted server for the backup and restore test.
The phone tests run without a call app before they exercise optional app features.
They cover registration, calls through a test gateway, group ringing, hold, transfer, and recovery.
The app tests cover routing deadlines, repeated requests, authorization, digits, playback, and recording.
The tests measure when the destination phone first rings.
The office group forwards unanswered calls after 15 seconds.
The server waits 5 seconds for a connected app to choose a destination.
When the app is offline, the server calls the configured phone immediately.
The checks create temporary settings and data directories and use loopback ports.

```sh
mise x -- cargo test --locked -p rusterisk-server --test sip_call the_packaged_phones -- --ignored
mise x -- cargo test --locked -p rusterisk-server --test process_recovery the_candidate_restores -- --ignored
```

On Apple silicon, request [Rosetta execution](https://developer.apple.com/documentation/apple-silicon/building-a-universal-macos-binary) explicitly when checking a macOS Intel candidate.

```sh
mise x -- just distribution-server-build x86_64-apple-darwin
mise x -- just distribution-server-check-content <candidate-directory> x86_64-apple-darwin
mise x -- just distribution-server-check-startup-rosetta <candidate-directory>
```

The runner reports `execution=rosetta` and rejects unsupported host combinations.
Translated startup doesn't establish native Intel performance.
Use `distribution-server-check-startup-target <candidate-directory> <target>` to select another native target explicitly.

The native plan and build commands accept a Cargo job count and a build timeout in seconds.
The defaults are two Cargo jobs and a 900-second build timeout.
The Windows build example uses one Cargo job and a build timeout of 1,800 seconds.

```powershell
mise x -- just distribution-server-plan x86_64-pc-windows-msvc 1 1800
mise x -- just distribution-server-build x86_64-pc-windows-msvc 1 1800
```
