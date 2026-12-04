# Contract vnext

Frozen by the merge queue from v44 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: a list of references (G79). A json field with `ref: <entity>` and `rules: { multiple: true }` (no
  options, no schema) holds a list of ids of that entity; `Field.ref_where` (YAML `ref_where: { <text field>:
  <value> }`, optional, only on such a list) narrows the targets to records holding those values. `Field::single_ref`
  and `Field::ref_list` tell the two kinds of `ref` apart. `rules.multiple` takes options or a `ref`, not both.
- Kernel: every write checks each id once against the writer's view of the target and the `ref_where` values
  (`field.ref_not_found`, 404, for an unknown, hidden or other-kind id; `field.repeated_option` for a repeat). The
  list filter `contains_any` takes ids for such a field and matches only items the reader can see. The entity meta
  names the target in `ref`, as for a single reference.
- Pack: `individual.subject_ids` (`ref_where: { kind: subject }`) and `individual.level_ids` (`{ kind: level }`),
  writable on create and update, filterable; migration `NEXT_individual_ref_lists.sql` (two nullable jsonb columns).
- Additive: no HTTP envelope changed; existing fields load and answer unchanged.

## Who must follow

- Packs that want a list of references (e.g. the subjects of a person) declare it this way instead of a plain json
  list.
- UI: a form picker over such a field sets `multiple: true` (the compiler refuses `multiple` elsewhere and requires it
  here: `ui.form.picker_multiple`).
