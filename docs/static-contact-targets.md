# Send calls to a fixed trunk address

The `contact` field in a [trunk](phone-settings.md#connect-an-outside-line) gives the server a target for outgoing calls.
The server replaces the user part with the route's `send` number.
For example, a contact of `sip:gateway@127.0.0.1:5070` and `send = "5551200"` direct a call to `sip:5551200@127.0.0.1:5070`.

Use a `sip` address compatible with the User Datagram Protocol (UDP).
A target can contain at most 2048 ASCII bytes.
The server rejects malformed hosts, malformed escapes, duplicate parameters, passwords, headers, and unsupported routing components.
The parser follows the address component roles in [RFC 3261 section 19.1.2](https://www.rfc-editor.org/rfc/rfc3261.html#section-19.1.2).

Omit `contact` to [learn the address](adr/learn-a-gateway-address-from-its-registration.md) from the registration of the gateway.
Setting a fixed contact alone creates no outgoing registration.
Provide the [registrar and address of record](outbound-registration-settings.md) when the provider requires registration.
