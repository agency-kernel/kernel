# Contract vnext

Frozen by the merge queue from v245 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Tutoring pack: every kind of person may hold a `situation_id`; it used to be a tutor's alone. An employer
  (`employer_id`, `employer_other`) stays a tutor's. The refusal says so: `individual.employer_of_tutor_only` (422,
  "Only a tutor has an employer") replaces `individual.situation_of_tutor_only`, which is gone. A tutor with an
  employer who becomes another kind of person is refused with it too, until the write also removes the employer.
- Four settings, each an empty list at first, say what a situation asks of a person: `person.situations_employed`,
  `person.situations_other_work`, `person.situations_studying`, `person.situation_required_kinds`. While they are
  empty nothing is asked, hidden or cleared.

## Who must follow

A client that matches `individual.situation_of_tutor_only` by name: match the new code. Anyone else, nobody: a write
that was accepted still is, until an agency fills one of the settings.
