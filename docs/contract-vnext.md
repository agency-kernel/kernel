# Contract vnext

Frozen by the merge queue from v284 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `background_check.in_force`, `next_check_at`, `remind_at`, state `run_out`: a validation holds for
  `background_check.valid_months` (12), its person is reminded `background_check.remind_days` (30) before the end and may
  then `send_next` it; the last decision holds until staff decide or the period ends (then `run_out`, and `resubmit`).
- Manifest: a command's `settings` (optional) names the tenant settings its `set` reads as `settings.<name>`.
- The end of a validation is an automation that `always_runs`, as the deletion of the document is.
- Setting `background_check.sessions` (`off` by default): with `when_planned` a tutorial or joint session is planned,
  moved or given a substitute only while that tutor's check is in force, and with `to_the_day` only if it still holds
  when the session starts (409 `occurrence.provider_not_checked`, `occurrence.substitute_not_checked`). Whoever is put on
  such a session as `provider` needs the same, then and when it moves. Sessions already planned stay.
- Manifest: a relation's `read: facts` with `shows` (optional): record rules read those bool, date or time fields of the
  one record about a person, whether or not the writer sees it. A rule names each field (`related.<name>.<field>`).
- Manifest: a record rule with `on_set` may say `also_on` (optional): by relation, the `fields` of the related record
  whose change asks the rule again, and `where`, the rows it is asked of.

## Who must follow

Nobody has to.
