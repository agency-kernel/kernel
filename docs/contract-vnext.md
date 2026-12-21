# Contract vnext

Frozen by the merge queue from v75 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Manifest` gains `registry_ui: Option<RegistryUi>` and the crate gains the module `manifest::registry_ui` (`RegistryUi`,
  `RegistryGroup`, `KeyUi`, `Risk`): how a console shows each config registry key (group, help text key, risk, order),
  read from `packs/core/config-registry.ui.yaml` with help texts in `packs/core/i18n/registry.<lang>.yaml` (ADR 029).
  The loader refuses an entry naming no key, an undeclared group, a taken order and a help key without English text.
- `kernel::config_explain` (`ExplainDoc`, `ExplainItem`, `Kernel::settings_explain`) and the route
  `GET /v1/settings/explain` (same access as `GET /v1/settings`: Cedar `view` on the tenant's `Settings`; same keys,
  order and effective values). Each item adds to the settings item's fields: `secret`, `levels` (`platform`, `pack`,
  `targeted`: `[{ "when": { <dimension>: <value>, "audience": [<role>] }, "value": ... }]`, `tenant`), `ceiling` (a
  `ceiling` key's platform value, else `null`), `org_unit_overrides` (units of the tenant with their own value), and
  the presentation: `group` (`{ id, label, order }`), `order`, `risk`, `help` (labels in `?locale=`, English
  otherwise). A secret key answers `null` for every value and an empty `targeted`:
  ```json
  { "items": [ { "key": "series.retro_edit_days", "type": "int", "label": "...", "secret": false, "value": 3,
      "source": "tenant", "default": 7, "levels": { "platform": null, "pack": null, "targeted": [], "tenant": 3 },
      "ceiling": 7, "min": 0, "max": 7, "options": [], "org_unit_overrides": 1, "can_edit": true,
      "group": { "id": "sessions", "label": "Sessions and series", "order": 1 }, "order": 70, "risk": "medium",
      "help": "..." } ], "version": 1 }
  ```

## Who must follow

Nobody: one new read route, no existing route or wire shape changes; code that builds a `Manifest` by hand (none outside the loader) sets
`registry_ui: None`.
