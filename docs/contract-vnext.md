# Contract vnext

Frozen by the merge queue from v334 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New setting `forms.agency_rules` (tenant), of a new type `form_rule_set`: the form rules an agency writes itself, a
  list of `{id, entity, fields, ...}` with `visible`, `required` and `read_only` conditions (ADR 033 decisions 14 to
  20). It is checked at each save, publish and restore like every value, and by default it is empty.
- New settings of the pack: `forms.agency_rules_max` and `forms.agency_rules_max_bytes`.
- A set that is refused names each rule and field at fault (422, `rule`, `field`): `config.form_rule_format`, `_limit`,
  `_not_open`, `_unknown`, `_reads`, `_fate`, `_blocks`, `_tie`, `_never`, `_loop`, `_unseen`.
- The `form_rules` a form is told, and the refusals of a write, count the agency's rules with the pack's, in the same
  shape. A pack that opens no entity to them (`agency_rules: open`) answers as before.

## Who must follow

- The console's settings, once they offer the conditions: the new type is a list no plain field can edit.
- Clients that read a form's `form_rules` have nothing to do.
