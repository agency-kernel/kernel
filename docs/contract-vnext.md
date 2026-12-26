# Contract vnext

Frozen by the merge queue from v204 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Two reason codes: `platform.no_candidates` and `platform.unknown_pack` (404), answered by the operators' new
  `GET /v1/platform/packs/{id}/dry-run` (row bo-packs-versions, ADR 029).
- The manifest exports `load_candidates` (`AP_PACKS_CANDIDATE_PATH`); `LoadedPack` gains `digest` and `PackOrigin`
  gains `name()` (the entry's directory name, never a path).
- The kernel gains `with_packs`, `platform_packs` and `platform_pack_dry_run` (module `platform::packs`) and an
  operator resource `Packs`, viewed by every operator role.

## Who must follow

Nobody on the tenant side: no tenant route changes. Code that builds a `LoadedPack` by hand adds its `digest`
(`manifest::packs::digest`). The operator console can list the packs and show a candidate's findings.
