# Contract vnext

Frozen by the merge queue from v310 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint's read model has a new kind, `fills` (G-PCW-41): one plain count against another (`of`, `over`),
  what is left capped by an optional third (`room`), an `over` of 0 read as `over_default` (at least 1). It reads
  0, 1 or 2 and sorts and filters like a count. `GET /v1/meta/{entity}` lists it in `read_model` as
  `{name, kind: "fill", type: "int", of, over, room, levels, label}`, `levels` being the three labels in order.
- A count's `sum` may name a whole-number field instead of a time span: `sum: { of: <int field> }`
  (`CountSum.minutes_between` is now optional and `CountSum.of` new; exactly one is set, checked at load).
- The tutoring pack's `individual` gains three read-model columns on every list and detail row: `places_offered`,
  `places_left` and `matching_status`, each sortable and filterable.

## Who must follow

Nobody must. A list may show `matching_status` with the labels of its `levels` (not matched, partly, fully) and
filter on it with `f.matching_status=0|1|2`. Pack code building a `CountSum` reads `minutes_between` as an
`Option` now.
