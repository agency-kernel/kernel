# Contract vnext

Frozen by the merge queue from v75 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Manifest` gains `registry_ui: Option<RegistryUi>` and the crate gains the module `manifest::registry_ui` (`RegistryUi`,
  `RegistryGroup`, `KeyUi`, `Risk`): how a console shows each config registry key (group, help text key, risk, order),
  read from `packs/core/config-registry.ui.yaml` with help texts in `packs/core/i18n/registry.<lang>.yaml` (ADR 029).
  The loader refuses an entry naming no key, an undeclared group, a taken order and a help key without English text.

## Who must follow

Nobody. No route or wire shape changes; code that builds a `Manifest` by hand (none outside the loader) sets
`registry_ui: None`.
