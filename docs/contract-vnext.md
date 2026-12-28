# Contract vnext

Frozen by the merge queue from v297 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

The manifest crate has a new public module `form_rules_agency`: it reads the form rules an agency writes and joins them to the
pack's (ADR 033, decisions 14 to 22). No pack opens an entity to them yet, so no answer of the server changes.

## Who must follow

Nobody: the module is new.
