# Contract vnext

Frozen by the merge queue from v174 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint's record rule may read settings: `settings: { <name>: <key> }`, used as `settings.<name>` in `require`.
  The keys are the tenant's (int, bool, text or text_list), and only a rule with `on_set` takes them.
- A person's record is held to the agency's limits, each off until it sets one: `person.teaching_min_age`,
  `person.engagement_past_start`, `person.engagement_min_months`, `person.postal_code_digits` and
  `person.department_roles`. Refusals, 422: `individual.tutor_too_young`, `individual.engagement_start_past`,
  `individual.engagement_too_short`, `individual.postal_code_invalid`, `individual.department_missing`.
- A learner's `specialty_ids` (reference items of kind `specialty`) with their `specialty_labels`; on another kind of
  person they are refused, 422 `individual.specialty_of_learner_only`.
- Always on, 422: `individual.exit_comment_missing` (the exit reason coded `other`),
  `individual.situation_of_tutor_only`, `learner.group_of_other_site`, `availability.hours_invalid` and
  `availability.dates_invalid`. Records already stored stay as they are until the field is written.

## Who must follow

A client that assigns a learner to a group of another site, or saves an availability that ends before it starts, is now
refused.
