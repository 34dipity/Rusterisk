# Register an outside line

Add `registrar` and `address` to a trunk in `rusterisk.toml` when the provider requires registration.
For a gateway with a fixed contact alone, omit both settings.
Use a different name and password for each account.
The [phone settings](phone-settings.md#connect-an-outside-line) describe how to grant access to a number.

```toml
[trunks.gateway]
username = "line"
password = "<line-password>"
contact = "sip:line@127.0.0.1:5070"
registrar = "sip:127.0.0.1:5070"
address = "sip:line@provider.example"
contact_user = "5550101"
```

Use the provider's values in place of the test addresses.
The [static contact](static-contact-targets.md) selects where to send outgoing calls.
The registrar receives `REGISTER` requests.
The address of record identifies the registered account.
The optional `contact_user` supplies the user part of the advertised Contact and defaults to `username`.
Choose a number that matches the incoming route if the provider calls back using the Contact.

## Addresses

The trunk uses the Session Initiation Protocol (SIP) over the User Datagram Protocol (UDP).
The registrar address omits the user.
The address of record omits the port and transport parameter.
The roles follow [RFC 3261 section 19.1.2](https://www.rfc-editor.org/rfc/rfc3261.html#section-19.1.2).
Each address fits in 2048 ASCII bytes.
The parser rejects passwords in addresses, duplicate parameter names, malformed escapes, headers, and unsupported routing parameters.
The server accepts up to 16 trunks.

## Startup and refresh

The server requests a one-hour registration and schedules refreshes from the [granted lifetime](outbound-registration-grants.md).
An initial registration waits one second.
The server can make up to ten retries for temporary failures at 60-second intervals.
A positive `Retry-After` takes precedence.
A permanent authentication rejection stops retries.
See [startup and transport handling](outbound-registration-startup.md) for the transaction limits and [authentication](outbound-registration-authentication.md) for the challenge sequence.

Use `--check-config --explain` to inspect the source and number rules.
Confirm registration, refresh, and received audio with the specific provider before routing real calls.
