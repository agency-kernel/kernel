# Contract vnext

Frozen by the merge queue from v307 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Setting `person.exit_required` (text list, empty by default): the answers asked of whoever is archived, `exited_on`
  and `exit_reason_id`. Archiving without the date is refused with 422 `form.field_required` (the entity metadata serves the
  condition to forms), without the reason with 422 `individual.exit_reason_missing`. Someone archived earlier is asked
  for the date when a write sends their status again, for the reason only when a write changes it or the status.
- An `individual` who leaves the status `archived` loses `exited_on`, `exit_reason_id` and `exit_reason` in the same
  write, whatever valid value it sends for them. Their history keeps the values.
- Manifest: a blueprint may have `clears` (optional): the nullable `fields` an update empties when it makes `when`, a
  comparison of `before` and `record`, true. A field that something earlier in the write is decided from (another
  `clears`, a code, a short text, a form rule, a list of choices) is refused there.

## Who must follow

- Whoever reads the exit date or reason of someone who came back: it is null from then on. Records changed before stay.
