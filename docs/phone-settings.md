# Route calls by number

Save the settings in `rusterisk.toml` under the directory you pass to `--config-dir`.
The default directory is `config`.
Keep the file private and replace every sample password before starting the server.

## Connect two phones

```toml
[extensions.101]
password = "<password-101>"

[extensions.102]
password = "<password-102>"
```

Register the phones at `127.0.0.1:5060` on the server computer.
Use the extension number for both the account and the authentication name.
Choose the User Datagram Protocol (UDP) and G.711 μ-law or A-law audio.
Dial `102` on phone 101 and answer on phone 102.
Calls work without a management account, web listener, or app.

For a different username, set `username = "alice"` under `[extensions.101]`.
The registration address uses the username unless you set `aor`.
The [packaged example](../config/rusterisk.toml) uses `alice` and `bob`.
Each phone has one registration slot.
A successful replacement sends future calls to the replacement phone.

For phones on a private network, set `sip` at the top of the file before any table.
Use an address on the server that both phones can reach, such as `sip = "192.0.2.15:5060"`.
Substitute your own address on the server and on each phone.
With `sip = "0.0.0.0:5060"`, the server listens on every IPv4 address and gives each phone the address that routes to it.
The sample transport carries unencrypted signaling and audio.
Use a trusted network.

The server exchanges audio on the ports 10000 through 20000.
If your firewall admits a smaller range, set it at the top of the file before any table.

```toml
audio_ports = { first = 10000, last = 10099 }
```

Each phone in a call uses two ports.
Calls to a web phone skip the ports that [browsers block](https://fetch.spec.whatwg.org/#port-blocking), such as 10080.
Restart the server after changing the range.
For a web phone, follow the [browser setup](browser-calls.md).

## Ring two desks together

Add a third extension and a group to the two phones.

```toml
[extensions.103]
password = "<password-103>"

[groups.600]
members = ["101", "102"]
timeout = 15
busy = "103"
no_answer = "103"
```

Dial `600` to ring both desks.
The first answer connects the call and stops the other desk ringing.
If both desks are busy, phone 103 rings immediately.
If nobody answers, phone 103 rings after 15 seconds.
Hanging up stops all ringing.

Use the same `timeout`, `busy` and `no_answer` settings on an individual extension to forward calls to its number.
The default ringing time is 15 seconds.
Choose a timeout from 1 to 300 seconds and a different local extension or group for each forwarding destination.
The server rejects forwarding loops.
A group can ring 1 to 16 distinct extensions.

## Connect an outside line

Add a trunk for a gateway or provider and one route for each number you want to connect.
The [office file](../examples/office/rusterisk.toml) includes a local test gateway.

```toml
[trunks.gateway]
username = "gateway"
password = "<gateway-password>"
contact = "sip:gateway@127.0.0.1:5070"

[[routes]]
from = ["gateway"]
number = "5550101"
destination = "600"

[[routes]]
from = ["101"]
number = "901"
trunk = "gateway"
send = "5551200"
```

The gateway can call group 600 by sending `5550101`.
Only phone 101 can dial `901` to call `5551200` through the gateway.
The server matches the authenticated phone or trunk and the exact number dialed.
The caller's displayed number has no authority to select a route.
Calls between local extensions and groups need no route entries.
A trunk needs an explicit incoming route and can reach only local numbers.
If the gateway sends a name instead of digits, put the name in `number`, such as `number = "home"`.
A route with a name needs trunks as its only sources.
Add the [registration settings](outbound-registration-settings.md) if your provider requires registration.

Omit `contact` if the gateway registers with this server and its address can change.
The gateway then registers the trunk's `username` as its address and uses the trunk's password.
The server sends calls to the registered address and reports the trunk as unavailable without one.
A trunk with `contact` refuses registrations.

Use `prefix` instead of `number` to let a phone call every outside number that starts with the same digits.

```toml
[[routes]]
from = ["101"]
prefix = "0"
trunk = "gateway"
```

Phone 101 can now dial `0312345678`, and the gateway receives the same number.
A route for the exact number wins over a local number, and a local number wins over a prefix.
The longest matching prefix wins over a shorter one.
Use `prefix = "+"` for every international number.
A prefix needs a trunk and refuses `send`.
A trunk can't use a prefix.

## Check before starting

```sh
rusterisk --check-config --explain --config-dir config
```

Read the lines starting with the caller's number or trunk name to check who can call each destination.
The lines with `rings` show group membership, timeouts, and forwarding.
A line such as `101 -> 0... -> gateway -> the dialed number` shows a prefix.
The command checks the settings without opening listeners or creating call data.
Correct the reported file and line if a setting fails.
A live call is still necessary to check registration and received audio.

The file can contain 1 to 64 extensions, up to 16 trunks and up to 4096 pairs of a source with a number or a prefix.
Local numbers contain 1 to 32 digits.
Outside numbers can start with `+`.
Quote numbers in values to preserve leading zeros.

## Turn on management

Add a management account only if you need remote diagnostics or [reloads](configuration-reload.md).
The default web address is `127.0.0.1:8088`.

```toml
[management]
username = "operator"
password = "<operator-password>"
read_only = true
```

Set `read_only = false` for an operator who needs to reload settings or place a test call.
A web listener outside loopback requires [encrypted connections](browser-calls.md).
To delegate one number to an app, configure the [call API](call-api.md).
