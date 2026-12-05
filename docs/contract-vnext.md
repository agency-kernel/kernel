# Contract vnext

Frozen by the merge queue from v51 or later (it numbers it when the branch lands). Changed: `surface.txt`
(branch kd3/occurrence-labels, lane KD3: G8, with G61's report half). `http.json` and `http-modules.json` unchanged.

## What changed

Additive: one optional pair of keys on a read-model label and one more label on the tutoring pack's report section;
nothing removed or narrowed.

- Labels (`LabelDecl.field`, `LabelDecl.ty` as `type`): a read-model label may copy one field of its target instead
  of its display, with that field's own type (checked at load: a field of the target that is neither json nor
  internal there; without `field`, a label is text as before). The kernel copies it when the reference is written and
  rewrites it when a write changes that field, in the writer's agency only. Record metadata (`read_model`) gives such
  a label its own type instead of `text`.
- Report sections: `occurrence_starts_at`, the session's start (a timestamp label, sortable, shown where the reader
  sees the session), rewritten when the session is moved. Sections opened before this version have none until a
  repair command fills them (GT12).

## Who must follow

- Reports pages and the mobile journeys: show each section's session date from `occurrence_starts_at` beside
  `occurrence_title`, and list event reports apart with `f.occurrence_kind`.
- Clients reading record metadata: a label's `type` may now be `timestamp` (or another field type), not only `text`.
- Translations: `field.report_section.occurrence_starts_at` (English and French given).
