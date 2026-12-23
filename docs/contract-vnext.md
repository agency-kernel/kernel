# Contract vnext

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

On the drafts version (kernel PR 339, landed); this adds publish, history and restore.

- On `Kernel`: `publish_config_draft`, `config_history`, `restore_config_version`; `kernel::config_versions::ConfigVersion`.
  Routes, same access as `/v1/settings` (Cedar `view` to read; `edit` and a tenant-wide admin to write):
  - `POST /v1/settings/draft/publish` with `{ "reason": "..." }`: `{ "version": n }`, one new version in one
    transaction (values, trail entries, the version, a snapshot of the whole overlay with the reason). 422
    `config.reason_required` for an empty reason, 404 `config.no_draft`, 409 `record.stale` for a stale draft, and
    the checks again against today's bounds and ceilings.
  - `GET /v1/settings/versions`: `{ "items": [{ "version", "reason", "published_by", "published_at",
    "restored_from", "overlay" }], "version": n }`, newest first.
  - `POST /v1/settings/restore` with `{ "version": n, "reason": "..." }`: publishes that version's overlay as a new
    version (`restored_from`); 404 `config.unknown_version`, and today's checks.
  - A secret key's value reads `{ "secret": true }` in a version (it is stored, so restore brings it back).
- New reason codes `config.reason_required` (422) and `config.unknown_version` (404, `version`).

## Who must follow

Nobody: new routes and codes only. Versions count every settings change (`PATCH /v1/settings` moves the version
too), but only publish and restore write a snapshot, so the history lists published versions.
