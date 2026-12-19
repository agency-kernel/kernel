# Contract vnext

Frozen by the merge queue from v63 or later (it numbers it when the branch lands). Changed: `http-modules.json`.

## What changed

Additive: the create preview (`POST /v1/occurrences?dry_run=true`) answers `checks` beside `dry_run` and
`record`: `provider_id` and `beneficiary_id` each `{state}` (`available`, `unavailable` or `unknown`). Warnings
only. G-PCB-5.

## Who must follow

Nobody: a client that ignores `checks` reads the preview as before; the planning page may show them.
