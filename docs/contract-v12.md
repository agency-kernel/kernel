# Contract v12

- **Status:** frozen by `tools/contract/bump.py` from [contract v11](contract-v11.md), on branch `feat/settings-api`.
  Shares the pending version with any pull request landing in the same batch; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v12/surface.txt` and `contracts/v12/http.json`; `http-modules.json` is v11's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: the agency settings API ([docs/ui-directory-settings-api.md](ui-directory-settings-api.md) §2). No existing
route, envelope or type changed.

- Routes, in the new `kernel` section of `crates/server/routes.yaml` (an action on a kernel Cedar entity, `resource:
  Settings`): `GET /v1/settings` (view) and `PATCH /v1/settings` (edit, `preview: true`).
- Envelopes `settings.get`, `settings.patch`, `settings.patch.dry_run`: `{ items: [{ key, type, label, value, source,
  default, min, max, options, can_edit }], version }`, a preview with `dry_run: true`. Refusals use the problem document
  as before: 403 `access.forbidden`, 422 per key, 409 `record.stale {entity: "settings", expected, current}`.
- Reason codes `config.not_tenant_scoped {key}` and `config.out_of_range {key, min, max}` (422).
- Surface: `manifest::KeyType::as_str`.

## Who must follow

- The UI lane building `settings@1`: render items by `type`, write through the PATCH, show each `errors[]` entry at its
  `params.key`, reload on 409.
- Packs: grant `view`/`edit` on `Settings` in their policies (the tutoring pack does: `<role>-sees-settings`,
  `admins-edit-settings`); without a permit the routes answer 403.
- Nobody else: modules see no change.
