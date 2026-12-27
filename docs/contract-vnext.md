# Contract vnext

Frozen by the merge queue from v275 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `volunteer_assessment` has four more values of `kind`, written by staff: `general`, `named`, `school_board`, `other`.
  They name their writer (`written_by`, new: the user id of a coordinator or manager) and are written with the new
  commands `write_up` (`birth_date`, `overall`, `remarks`) and `turn_in`, by that writer alone. `birth_date` is internal.
- `person_id`, `site_id`, `commitment_starts_on` and `commitment_ends_on` may now be null: the days on the four kinds,
  the person and the site on `school_board` and `other`. On the three moments nothing changes.
- New read-only label `writer_label`; filter `written_by`.
- Who an assessment is about cannot open it, whatever their roles (403). Every decision on one of the four kinds is made
  by someone other than its writer (`volunteer_assessment.own`).
- A blueprint may declare `create: { not_caller: [<uuid field>] }`: a create that names the caller there is refused (403)
  before anything is read.
- Reasons `volunteer_assessment.not_writer` (409), `.writer`, `.kind_off`, `.person_required` and `.birth_date` (422).
- Settings `volunteer_assessment.kinds` (the kinds in use) and `general_by`, `named_by`, `school_board_by`, `other_by` (the
  roles that may write each).

## Who must follow

A screen that lists volunteers' assessments must accept a row without a person, a site or a commitment.
