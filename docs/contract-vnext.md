# Contract vnext

Frozen by the merge queue from v65 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `AccessDecl.summary` (G41): fields, labels or computed columns of a blueprint that a reader who may only
  `view_summary` a row reads. Such rows are listed and read by id with every other column null for that reader
  (stored fields, labels, internal fields, counts, ages and lookups), and the record's history needs `view`.
  New Cedar action `view_summary`. Additive: a blueprint without a summary loads and behaves as before.
- New reason `list.summary_only` (422, `field`): a list filter, sort, search or group outside the summary, by a
  reader who may read some rows as a summary only, refused before any read.

## Who must follow

- Packs: nothing to change. A pack that grants a narrow read of a record (a guardian and a child's profile)
  declares `access.summary` and permits `view_summary` instead of `view`.
- Clients: a list may answer `list.summary_only`; show its message. A field outside the summary reads null.
