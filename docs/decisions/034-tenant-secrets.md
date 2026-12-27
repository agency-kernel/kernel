# 034. Tenant secrets: encrypted in a kernel table, write only, read only by an adapter at use

- **Status:** proposed
- **Date:** 2026-12-22

## Context

Every provider connector a tenant can turn on (email, SMS, push, video, calendars, AI; planning of 22 Dec) needs a
credential that belongs to the tenant: an API key, an SMTP password, an OAuth refresh token. The tenant admin enters
it, the tenant pays for the account behind it, and the platform must never be able to use one tenant's key for
another. The kernel has no place for such a value today: the config registry can mark a key `secret` (it is then
never answered, ADR 029 item 4), but no secret key is tenant-scoped and a tenant value is stored in clear in
`config_values`. A database dump, a log line, an outbox event or an audit row that held a credential in clear would
leak a paying customer's account. This is tier 1 (identity, tenancy, integrity): every connector row waits on it.

## Decision

1. **One kernel table, under the tenant's RLS.** `tenant_secrets` is a kernel internal table (ADR 003): tenant,
   id, `name`, `version`, the sealed value (nonce and ciphertext, as base64 text: the catalogue has no byte column
   type and needs none for this), the id of the key that sealed it, and who set it when.
   One row per tenant and name (unique index). Forced row-level security like every tenant table; it is not an
   exposed entity, so no record, list, view or Cedar policy reaches it.
2. **Encrypted before it reaches the database.** The kernel seals each value with AES-256-GCM, a random 96-bit
   nonce per write, and as associated data the tenant id, the name and the version: a ciphertext copied to another
   tenant, name or version does not open. The library is `ring`, already in the dependency tree through rustls (no
   new crate). The keys come from one environment variable of kind `secret` (`AP_SECRETS_KEYS`, declared in
   `config/env.yaml`): one or more 32-byte keys with ids; the newest seals, every listed key opens. Neither the
   database nor SQL ever sees a key or a value in clear (no `pgcrypto`: its key would travel in the query text, to
   the logs and `pg_stat_statements`). With the variable unset the store refuses every write
   (`secrets.not_configured`, 409) and every connector reads as "not connected"; nothing else fails.
3. **Names are declared.** A secret's `name` is a key of the config registry declared `secret: true`, of tenant
   scope and type `text` (ADR 024). A write for any other name is refused: a key the registry does not declare
   (`secrets.unknown_name`), one not marked secret (`secrets.not_secret`) or not of tenant scope
   (`config.not_tenant_scoped`). Such a key's tenant value lives only in `tenant_secrets`; `config_values` never holds
   it. (No tenant-scoped secret key exists today: nothing moves.)
4. **Write only through the edge.** The same principals as the settings write (Cedar `edit` on `Settings`, a
   tenant-wide admin, ADR 029 decision 6) set, replace and delete a secret:
   - `PUT /v1/settings/secrets/{name}` with `{ "value": "..." }`: a new version replaces the old one in the same
     transaction; no earlier value is kept (rotation is a replace, and a key leaked once is not restorable).
   - `DELETE /v1/settings/secrets/{name}`.
   - `GET /v1/settings/secrets` (Cedar `view`): for each declared secret key, whether it is set, its version, who set
     it and when. Never the value, its length, a prefix or suffix, or a hash of it (a short secret's hash can be
     guessed).
5. **Read only by an adapter, at use.** The kernel opens a secret only inside the tenant's own session, for the
   adapter that sends with it (`Kernel::secret_for(ctx, name)`), at the moment of sending. The value is a
   `SecretValue` type with no `Serialize`, no `Display`, a redacted `Debug`, and no `Clone`; it cannot be put in a
   record, a response, an outbox event or a log line by accident. An outbox event carries the secret's name, never
   its value; the adapter resolves it at delivery. A tenant's secret is opened only for that tenant's own sends
   (the session's tenant binds the read and the associated data binds the row). Adapters depend on `kernel-api`
   only, so they read through the port `kernel_api::secrets::Secrets` (`secret_for(ctx, name)`, ADR 010), which the
   kernel implements; the tenant is the context's, never an argument, and the port is not a module capability.
6. **Audited without the value.** Set, replace and delete each write a change row with the name, the new version,
   who and when, and the secret marker `{"secret": true}` for from and to, and a row of the audit log with the same
   marker and the person's `reason` (ADR 029 item 4; without one the server writes it). A reason that holds the new
   value is refused; the stored value is not opened to compare (point 5), so a reason that names the old one, or any
   other secret, is kept as typed: the page warns beside the field. A failed open (wrong
   key, a row tampered with) is logged with the name and the key id only, and the adapter reads as failing.
7. **Rotation of the platform key.** A row records the id of the key that sealed it. Adding a new key to the
   variable seals new writes with it at once; re-sealing older rows with it is a kernel command (an operator step
   once the platform door exists, ADR 029). A key is removed from the variable only when no row names it, which the
   command reports.
8. **A port for other stores later.** Sealing and opening sit behind a small kernel trait, so a managed key or
   secret service (a paid service: only with the owner's yes) can replace the environment keys without touching the
   table's callers.

## Alternatives

- **In clear under RLS only:** RLS stops another tenant's query, not a dump, a backup, a replica or a log of a
  statement. Rejected.
- **`pgcrypto` in the database:** the key and the value travel in SQL text and parameters, into the database's
  logs and statistics. Rejected.
- **An external vault or cloud KMS now:** a paid service, and one more system for the demo to depend on. The trait
  of decision 8 keeps it possible later.
- **Secrets in the identity provider (Zitadel):** it stores user credentials, not a tenant's provider keys, and it
  is used through its API only (ADR 006). Rejected.
- **A hash or the last four characters shown to the admin:** a short key's hash can be searched, and a suffix
  narrows it. The admin sees set, version, who and when only.

## Consequences

- Connectors (c-provider-config and every adapter row) store a secret reference (the name), never a value, and
  read the value only through `secret_for` at send time.
- Losing `AP_SECRETS_KEYS` loses every tenant's secrets: the tenants re-enter them. The variable is part of the
  deployment's secrets, backed up with them, never with the database.
- A tenant export never contains a secret value; a restore needs the same keys.
- A support grant (ADR 029 decision 3) reads no secret: `secret_for` serves the tenant's adapter only, not a
  person.

## Enforcement

Tier 1. Each wall has a test and a mutation entry that removes it:
- The value is never answered: `GET` and `PUT` responses, the change log and an error never contain it.
- A ciphertext copied to another tenant's row, or under another name, does not open (associated data).
- One tenant's session never opens another tenant's secret (RLS and the session's tenant).
- An undeclared, non-secret or not tenant-scoped name is refused (`secrets.unknown_name`, `secrets.not_secret`,
  `config.not_tenant_scoped`); a writer without the settings `edit` decision or
  without a tenant-wide membership is refused.
- With `AP_SECRETS_KEYS` unset a write is `secrets.not_configured` and nothing is stored.
- `SecretValue` has no `Serialize` or `Display` and a redacted `Debug` (a compile-time check in a test).
- A fitness check: no outbox payload type and no response type holds a `SecretValue`.
