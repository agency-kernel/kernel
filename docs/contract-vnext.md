# Contract vnext

Frozen by the merge queue from v301 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A guardian edits their child's record (f-guardian-child): a blueprint may declare `access.guardian_update: { by,
  fields }`, and the new Cedar action `guardian_update` grants it. Its load checks are `self_update`'s, with
  `guardian_view` in place of `self_view`. Each field must also be one the guardian reads (`guardian_view` or
  `summary`). `PATCH /v1/records/{entity}/{id}` setting only those fields, by a caller acting as themself, reaches a
  row they read as a summary only, where its person is one of their children. Any field it sets or checks that they
  do not read is refused `field.hidden`. The answer is the record as they read it. On those rows a summary also
  carries `version`, and a list row carries `_can.guardian_update`. In the tutoring pack, a parent edits a learner
  child's names, contacts, address, birth date and gender, never the site, status, kind or account. The
  `individual.exit_before_entry` rule now runs only when an entry or exit date is set.

## Who must follow

Nobody has to. A child's row may offer an edit form for its `guardian_update` fields where `_can.guardian_update` is
true.
