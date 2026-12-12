---
date: 2026-12-12
status: proposed
---

# Keep the phone realm with the server data

## Context

[RFC 3261 section 22.1](https://www.rfc-editor.org/rfc/rfc3261.html#section-22.1) requires globally unique authentication realms.
A shared product name gives unrelated phone systems the same realm.
The [Digest decision](bind-inbound-digest-challenges-to-configured-realms-and-algorithms.md) ties inbound challenges to endpoint credentials.

## Decision

Give each server database one [random 16-byte identifier](https://sqlite.org/lang_corefunc.html#randomblob).
Use the identifier in a name under the [reserved domain](https://www.rfc-editor.org/rfc/rfc2606.html#section-2) `.invalid` for inbound phone authentication.
Use the same name across reloads and restarts.
Keep provider challenges independent.

## Alternatives

Requiring a domain name adds a setting before two local phones can register.
Generating a name at every startup invalidates a phone's saved association with the previous realm.

## Consequences

The database needs a migration.
A restored backup represents the same phone system.
Start independent installations with separate databases.
Revisit the choice if phones need an administrator's fixed domain.

## Confirmation

Compare challenges across independent installations, a reload, and a restart.
Check registration and transfer with the same realm and outbound registration with the provider's realm.
