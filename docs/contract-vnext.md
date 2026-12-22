# Contract vnext

Frozen by the merge queue from v88 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Tenant config drafts (ADR 029 decision 6): `kernel::config_versions` (`ConfigDraft`, `DraftDoc`, `secret_marker`)
  and on `Kernel`: `config_draft`, `save_config_draft`, `discard_config_draft`. Routes, same access as `/v1/settings`
  (Cedar `view` to read; `edit` and a tenant-wide admin to write):
  - `GET /v1/settings/draft`: `{ "draft": null | { "base_version": n, "changes": { "<key>": <value or null> } }, "version": n }`.
  - `PUT /v1/settings/draft` with `{ "base_version": n, "changes": {...} }`: saves the one draft of the tenant
    (replacing it); nothing applies. Every change gets the settings checks at once (422 `config.not_tenant_scoped`,
    `config.out_of_range`, ...); no change is 422 `record.nothing_to_change`; a `base_version` that is not the
    current version is 409 `record.stale`.
  - `DELETE /v1/settings/draft`: `{ "draft": null }`; 404 `config.no_draft` when there is none.
  - A secret key's value reads `{ "secret": true }` in a draft.
- New reason code `config.no_draft` (404).

## Who must follow

Nobody: new routes and a new code only. Publish, history and restore come in a later version.
