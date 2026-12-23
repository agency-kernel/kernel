# Contract vnext

Frozen by the merge queue from v119 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Tutoring pack: a settled remote tutorial is answered for by `confirm_held`, `absent_beneficiary`, `absent_provider`
  or `absent_both` and reopened by `allow_rejustify_<state>` (generic command route). Occurrence gains `absent_party`,
  `absence_reason`, `justified_at`, `rejustify_allowed` and the computed `justification` (`to_justify`, `justified`), a
  list filter. New reasons `occurrence.not_remote`, `occurrence.already_justified`, `occurrence.justify_window_closed`
  and `occurrence.own_session` (409).

## Who must follow

Nobody: the fields and commands are new, and no route changes shape.
