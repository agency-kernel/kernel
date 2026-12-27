# Contract vnext

Frozen by the merge queue from v255 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New record `volunteer_assessment` (generic routes `/v1/records/volunteer_assessment`): the assessment of someone who
  serves a commitment, one per `kind` (`start`, `middle`, `end`; more kinds will follow) and `school_year`; fourteen lines
  answered `not_acquired`, `in_progress` or `acquired`, and remarks. Apart from the pupils' `assessment`. It takes no
  plain update: `fill_in` writes the answers. Other commands: `hand_in`, `approve`, `send_back`, `discard`,
  `reinstate`. Reasons `volunteer_assessment.own` and `.no_mark` (409), `.days` and `.person_not_eligible` (422).
- Settings `volunteer_assessment.*`: which open by themselves (`moments`, none by default) and for which volunteers
  (`roles`); for each moment, `<moment>_timing` (`commitment` or `fixed_day`) and `<moment>_on` (`MM-DD`), with
  `start_after_days` and `end_before_days` for the commitment's; who writes (`filled_by`: `tutor`, and `coordinator` where
  listed); what each form requires (`required_at_start`, `required_midway`, `required_at_end`).
- A text setting may declare the format `month_day`: `MM-DD`, never 29 February.

## Who must follow

Nobody has to. A screen of volunteers' assessments lists this record; the person sees their own, staff those of their
sites.
