# Contract vnext

Frozen by the merge queue from v244 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New record `background_check` (generic routes `/v1/records/background_check`): the result of a tutor's background
  check, one per person. The tutor creates it (`document`, `issued_on`, `sworn`) and corrects it with `resubmit`; staff
  in scope run `approve`, `turn_down` (a reason from a closed list) and `reopen`; nobody on their own (409
  `background_check.own_check`). It has no plain update.
- Settings `background_check.documents`, `background_check.criminal_record_months`,
  `background_check.honorability_months`: what is accepted and how old, read when the entry is written.
- Matching does not read it yet.

## Who must follow

Nobody has to.
