# Contract vnext

Frozen by the merge queue from v222 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint may declare `follows`: the fields that copy a related record's while a condition holds, or once at the
  creation (ADR 046). Checked at load; nothing reads it yet and no pack declares one.

## Who must follow

Nobody.
