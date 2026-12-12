# Check call requests and event streams

The [Node.js fixture](../tests/interop/node-calls/) uses the built-in HTTP client to exercise the Rusterisk call API.
It runs on a local server with synthetic credentials.
It opens an event stream, reads a snapshot, retries an origination, checks permission limits, and reconnects after hangup.
The fixture shares the event parser with the browser call tests.

The fixture no longer depends on the historical Asterisk client.
The [locked dependencies](../tests/interop/node-calls/package-lock.json) support development checks.
Run `mise x -- just node-check` to check types, source rules, formatting, and behavior.
Run `mise x -- just security` to check the locked packages for advisories.
The audit accepts no outstanding npm findings.
