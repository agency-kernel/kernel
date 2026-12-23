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
- `kernel-api` gains the module `secrets`: the type `SecretValue` and the port `Secrets` (`secret_for(ctx, name)`), which adapters read through. It is not a module capability (`CAPABILITIES`): modules never read a secret.

## Who must follow

Nobody today: the pack declares no tenant secret key yet, so no existing call changes its answer. A console page
for connections (c-console-connections) uses these routes. A client that writes a secret key through
`PATCH /v1/settings` gets `settings.secret_key` from now on.
