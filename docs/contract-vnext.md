# Contract vnext

Frozen by the merge queue from v62 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Additive: a read-model declaration, `list_labels`, and two list columns on people; nothing removed or narrowed.

- `read_model.list_labels` (`ListLabelsDecl`: `name`, `of`, `label`): the names of the items of a ref list (G79),
  read on list rows (G-PCA-6). The column is a JSON list `[{"id": "<uuid>", "label": "<display>"}]`, one entry per
  id in the field's order. Each label is the target's `display` under the reader's own view of the target: `null` for
  a record the reader may not see (or with the target's module off), its id still listed. The column is `null` when
  the field is. It is read in the list query itself (no extra query), never stored, never sorted, filtered or
  searched. `of` must be a ref list of the blueprint, not internal, into a target with an access map and a display of
  plain fields (checked at load). A single record read carries no list labels, as with lookups.
- The tutoring pack's `individual` lists gain `subject_labels` and `level_labels` (of `subject_ids`, `level_ids`).

## Who must follow

- Nobody has to. A screen that shows a ref list's names reads the `*_labels` column of its list rows, not one read
  per id. Code that matches every `ReadModel` field adds `list_labels`.
