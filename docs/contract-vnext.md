# Contract vnext

Frozen by the merge queue from v214 or later (it numbers it when the branch lands). Changed: `surface.txt`, `http.json`.

## What changed

- `http.json`: every item of the settings document (`GET /v1/settings`, `PATCH /v1/settings` and its dry run) carries
  `unit`: `"seconds"`, `"minutes"`, `"hours"`, `"days"`, or null for a key that is not a duration (G-PCL-30). The
  value stays in that unit: a client that ignores `unit` reads and writes exactly what it did before.
- `surface.txt`: manifest `KeyDecl` gains `unit: Option<DurationUnit>`, the new enum `DurationUnit` (Seconds, Minutes,
  Hours, Days) with `ALL` and `as_str`. A registry entry may write `unit:`; on a non-int key it is refused
  (`config.unit_not_int`), and an int key named for a unit (`..._minutes`) must declare that one
  (`config.unit_missing`).

## Who must follow

- Packs: an int config key whose name ends in `_seconds`, `_minutes`, `_hours` or `_days` declares the matching
  `unit:` or the pack no longer loads. Every key of the core registry declares it in this branch.
- Clients of the settings API: nothing required (an added field). The settings block shows a duration in a unit people
  read when `unit` is set; other clients may do the same.
