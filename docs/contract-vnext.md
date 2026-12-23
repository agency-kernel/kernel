# Contract vnext

Frozen by the merge queue from v96 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint may declare `form_rules` (ADR 033): when a field is shown, required or read-only. `manifest::form_rules`
  holds the declaration; `Blueprint` gains the list (empty by default). Config keys `forms.rules_max` and
  `forms.expression_max_length` limit it at load.

## Who must follow

Nobody has to: every key is optional, and a pack without `form_rules` behaves as before.
