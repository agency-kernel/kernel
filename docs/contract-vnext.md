# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Tenant secrets (ADR 034, c-secrets), write only:
  - `GET /v1/settings/secrets` (Cedar `view` on `Settings`) lists each declared secret key: `name`, `label`, `set`,
    `version`, `set_by`, `set_at`. It never gives the value or anything derived from it.
  - `PUT /v1/settings/secrets/{name}` with `{ "value": "<text>" }` sets or replaces a secret and answers its new
    state. `DELETE /v1/settings/secrets/{name}` removes it (204). Both need Cedar `edit` on `Settings` and a
    tenant-wide admin acting for themself (`access.not_admin` otherwise).
- New refusal codes:
  - `secrets.not_configured` (409): the deployment has no `AP_SECRETS_KEYS`.
  - `secrets.unknown_name` (422) and `secrets.not_secret` (422): the name is not a declared key, or not a secret one.
  - `secrets.too_long` (422): the value is longer than `secrets.value_max_bytes`.
  - `settings.secret_key` (422): `PATCH /v1/settings` now refuses a key declared `secret: true`. Its value lives
    only in the secret store.
- New config key `secrets.value_max_bytes` (platform and pack scope).
- Provider connections (ADR 037, c-provider-config part 1):
  - `GET /v1/settings/connections` (Cedar `view` on `Settings`) lists every declared kind (`packs/core/connections.yaml`)
    with `label`, `recipients`, the `providers` on offer and the connection, if any: `provider`, `state` (`off`,
    `testing`, `on`, `failing`), `version`, `settings`, `last_failure`, `changed_by`, `changed_at`.
  - `PUT /v1/settings/connections/{kind}` with `{ "provider": "<id>", "settings": {...}, "off"?: bool }` chooses or
    changes the provider (Cedar `edit` on `Settings`, a tenant-wide admin). Creating a connection, moving it to a
    provider or changing a `routes_credential` setting deletes that provider's secrets in the same transaction.
  - New refusal codes (422): `connection.unknown_kind`, `connection.unknown_provider`, `connection.unknown_setting`,
    `connection.bad_setting`, `connection.private_host`, `connection.missing_setting`, `connection.undeclared_reason`;
    and `connection.bad_provider` (500) for a deployment that declares a provider wrongly.
  - `kernel-api` gains the module `connections`: `ProviderDecl`, `SettingDecl`, `SettingType`, `SettingValue`,
    `Connection`, `ConnectionState`, `Outcome`, and the port `Connections` (`connection`, `connections`, `report`)
    for adapters. Not a module capability.
  - `manifest` gains `Manifest::connection_kinds` and the type `ConnectionKind`.
- `kernel-api` gains the module `secrets`: the type `SecretValue` and the port `Secrets` (`secret_for(ctx, name)`), which adapters read through. It is not a module capability (`CAPABILITIES`): modules never read a secret.

## Who must follow

Nobody today: the pack declares no tenant secret key yet, so no existing call changes its answer. A console page
for connections (c-console-connections) uses these routes and `/v1/settings/connections`. Adapters (K-CONN)
declare their providers and read through the `Connections` port; no provider is registered yet. A client that writes a secret key through
`PATCH /v1/settings` gets `settings.secret_key` from now on.
