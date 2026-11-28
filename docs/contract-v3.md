# Contract v3

- **Status:** frozen with branch `feat/reports` (planning step 13, PR #42).
- **Base:** [contract v2](contract-v2.md) (commands as config, PR 39), which landed first; this branch first froze
  these changes as v2 and renumbers them as v3 (contract-v1 §5). Everything v2 freezes stays as it is, except what is
  listed below.
- **Files:** `contracts/v3/surface.txt` (changed), `contracts/v3/http.json` and `contracts/v3/http-modules.json`
  (copied unchanged from v2), digests in `contracts/frozen.yaml`.

## What changed

All changes add to v2. Nothing is renamed or removed, and every v2 pack, module and client still loads and works.

| Shape | Change | Who must follow |
|---|---|---|
| Blueprint `relations` (`RelationDecl`) | New optional key `read: caller` (default, the v1 behaviour) or `read: kernel`. With `kernel`, guards, locks and record rules read the related record with the kernel's rights. It is accepted at load only for a record's fixed link to one parent: one record by its id, through a `ref` field that is not in the update list and is written by no command. | Nobody. Packs may use it for parent links (a child record held to a parent its writer may not see) |
| Routes | `POST /v1/reports/{id}/sections` (opens a report's sections, action `view` on `report_section` by the report's id) and `GET /v1/report-digest` (the daily site staff report), from the new `reporting` module | Clients of the reporting module |
| Reason codes | `report_section.incomplete`, `.own_section`, `.locked`, `.report_signed`, `.not_open` (params `status`), `.no_participant`, `.too_many` (params `max`), `report_digest.bad_day` (params `day`) | Clients rendering refusals by code (labels in `packs/core/i18n`) |

One behaviour change without a change of shape: generic list routes (`GET /v1/records/{entity}`, `/count`,
`/export.csv`) now refuse a query parameter they do not read with 422 `field.unknown`. That covers anything other
than `q`, `filter`, `sort`, `offset`, `limit`, `f.<field>`, plus `by` for counts and `fields` for exports. A
`limit` or `offset` that is not a number is 422 `field.wrong_type`. Before, these were silently ignored, which answered
with every row the caller sees (lesson rep-5). A client that sent unknown parameters must stop sending them.
Both reason codes already existed.

## Open items

As in v1 §6 and v2. O9 (module slots and `bound` copied per module) now has a second copy, in `mod-reports`.
