# Inbound authentication

The phone server authenticates incoming Session Initiation Protocol (SIP) `REGISTER` and initial `INVITE` requests.
Each extension or trunk in `rusterisk.toml` supplies its own username and password.
The username defaults to the number on an extension.
Each server database has a [distinct phone realm](adr/keep-the-phone-realm-with-the-server-data.md).
The name starts with `rusterisk.` and ends with `.invalid`.
The same 32 hexadecimal digits appear between them after a reload or restart.
Use the realm from the server challenge when registering a phone.
Outbound registration uses the provider's realm.
The phone settings use the default Digest algorithm `MD5`.
The underlying signaling library also supports `SHA-256` and `SHA-512-256` through typed algorithm preferences.
The [inbound challenge decision](adr/bind-inbound-digest-challenges-to-configured-realms-and-algorithms.md) records the compatibility and browser constraints.

Each challenge offers `auth` and `auth-int`, `charset=UTF-8`, and `userhash=true`.
The engine prepares configured usernames with UsernameCasePreserved and passwords with OpaqueString before hashing.
Plain usernames, hashed usernames, and supported `username*` encodings resolve to the configured credentials.
The response calculation uses the actual method, Digest URI, and entity bytes.
Displayed caller identification doesn't select credentials or the source for routing.
Authentication fails when distinct auth objects resolve to the same prepared identity within one realm.

Each issued nonce binds its realm, algorithm, peer address and port, Call-ID, expiry, and replay counter.
Nonces expire exactly sixty seconds after the engine issues the challenge.
Counters advance only after credentials and endpoint identification succeed.
Failed authentication preserves another outstanding valid nonce.
The engine bounds nonce state at 128 entries and checks the complete challenge response before publishing new nonce state.

Authenticated initial INVITEs reject unsupported `Require` option tags with `420` and an `Unsupported` field.
Malformed option tags receive `400`.
An oversize unsupported-option response receives a bounded `513` response.
Rejected transactions preserve unrelated calls and use the normal cached-response and acknowledgment paths.
