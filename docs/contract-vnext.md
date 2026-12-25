# Contract vnext

Frozen by the merge queue from v164 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A `multiple` field may say how many values it holds at most (`rules.max_count`), options and references alike; the
  field's metadata carries it.
- New refusal code: `field.too_many` (422; `field`, `max`).

## Who must follow

Forms: stop at `rules.max_count` choices where it is given. No field of the pack has one yet.
