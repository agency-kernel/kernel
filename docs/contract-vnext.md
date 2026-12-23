# Contract vnext

Frozen by the merge queue from v117 or later (it numbers it when the branch lands). Changed: `surface.txt`,
`http.json`.

## What changed

- A person (`/v1/records/individual`) carries the answers given when they join, all nullable, written on create and
  update: `situation_id`, `employer_id` or `employer_other`, `sector_id`, `establishment_id` or
  `establishment_other`, `establishment_department`, `curriculum_id`, `wish_site_ids` (at most three sites, the first
  choice first), `second_contact_name`, `second_contact_link`, `second_contact_email`, `second_contact_phone`,
  `partner_id` and `club_id`. Staff also keep `exit_reason_id` (internal, never shown to the person), with
  `exit_reason` as its comment, and `engagement_custom_end_on`: `engagement_ends_on` is that date when it is set.
- Read only, on list rows: a label for each reference, `wish_site_labels`, and `situation_code`, the situation's code.
  A condition compares the code or the id, never a label.
- The second contact is internal: the staff who read the person's own contacts and the person read it, anyone else
  reads null. The other answers read like the person's level and programme.
- On an update, a list of references (a json field with `ref`) keeps the ids the record already holds, also those the
  writer does not see: they may stay, move or go. An id it does not hold is checked as before. A preferred site
  outside the reader's reach comes with a null label: a client shows a neutral text for it.
- A reference item may be of six more kinds: `situation`, `employer`, `sector`, `establishment`, `curriculum`,
  `exit_reason`.
- Two more refusal codes, 422: `individual.other_with_choice` and `individual.too_many_wishes`.

## Who must follow

The answers a person carries ask nothing of anyone: every field is optional and no existing one changed. A client that
lists the kinds of reference items in its own code adds the six new ones to show them.
