# Contract v19

Frozen by `tools/contract/bump.py` from v18. Changed: `surface.txt`, `http-modules.json`.

## What changed

Mostly additions, plus one tightening: the bodies of five module writes now refuse unknown fields. Nothing removed
or renamed.

- **Previews of planning writes** (`surface.txt`, route registry): `POST /v1/occurrences`, `POST /v1/occurrences/{id}/edit`,
  `POST /v1/series` and `POST /v1/series/{id}/extend` are `preview: true`. With `?dry_run=true` they run the same
  unit of work and roll it back.
  - The answer is the write's own envelope with `"dry_run": true` and status 200. A one-off create answers
    `{"dry_run": true, "record": ...}`.
  - The four preview envelopes are frozen in `http-modules.json` (`*.preview`).
  - A refusal is identical to the write's (same status, code and params): a conflict still gives only the visible
    clashes plus the hidden count.
- **Route inputs** (`surface.txt`): five module writes declare `input:`. Each input has a name, a type and
  optionally `required`, `options`, `only_if`, `field` (the entity field it fills), `of` and `except` (for an
  object of a command's inputs), and `items` (for a list).
  - Tightening: these five bodies now refuse unknown fields with axum's 422 plain-text rejection, as for any
    malformed body.
  - The edit route also takes `move_inputs`: the move command's inputs except `starts_at` and `ends_at`, which the
    edit fills itself. It is for a group session (a joint session) whose slot the edit changes.
- **Occurrence rows** (`http-modules.json`): the list and detail rows of `/v1/occurrences` carry
  `can: {"occurrences.edit": [scopes]}`, the scopes of the series edit the caller may use from that row.
- **Series create** (`http-modules.json`): the answer carries `recurrence: {count, first_start, last_start,
  last_on}`, on the write and on its preview.

## Who must follow

- The UI (`spikes/s4-ui`): it may read `input` from the route registry instead of `fixtures/core/calls.yaml`. It may
  drive the scope choice of the series edit from `can["occurrences.edit"]`. It must stop sending body fields that
  are not declared.
- Clients posting extra fields to these five routes: remove them.
