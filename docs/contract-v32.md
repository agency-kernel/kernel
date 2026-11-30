# Contract v32

- **Status:** frozen by `tools/contract/bump.py` from [contract v31](contract-v31.md), on branch
  `feat/people-profile` (D1). Numbers follow landing order; on a conflict in
  `contracts/`, run `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v32/surface.txt`; `http.json` and `http-modules.json` are v31's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: five reason codes, profile fields on the tutoring pack's individual, a filter operator and a computed
expression; nothing removed or narrowed except that a new or renamed name takes at least two characters.

- Reasons (422, no params): `individual.name_too_short` (first or last name under two characters, on create and when
  a name changes), `individual.birth_date_out_of_range` (not between 3 and 100 years before now),
  `individual.engagement_months_not_offered` (an engagement runs 3, 6 or 12 months), `individual.exit_before_entry`,
  `individual.manager_not_staff` (`managed_by` names a staff individual other than the person).
- The individual gains, all nullable and in its create and update lists: `gender` (female, male, other,
  undisclosed), `birth_date`, `email`, `phone`, `address_line`, `postal_code`, `city`, `department`, `managed_by`
  (a reference to a staff individual, with the label `managed_by_label`), `modes` (multi-select: in_person, remote),
  `volunteer_roles` (multi-select: teacher, civic_service, other), `entered_on`, `exited_on`, `exit_reason`,
  `engagement_starts_on`, `engagement_months`, `hours_target` (0 to 2000), `info_meeting_on`, `rules_accepted_on`,
  `record_validated_on`, `contract_signed_on`, `certificate_on`, `notes`; computed `engagement_ends_on` (start plus
  the months) and `onboarding_steps` (0 to 5, the onboarding dates set). `status` takes `pre_registered` and
  `suspended` besides `active` and `archived`.
- Field masks: `email`, `phone`, `address_line`, `postal_code`, `city`, `notes`, `exit_reason`, `birth_date` and
  `gender` are internal: managers and the coordinators of the person's site read them, every other reader reads null
  (record, list, export). `birth_date` and `gender` are neither filters nor sorts.
- Filters (`docs/filters.md`): `contains_any` (`values`) on a multi-select: the row's list holds at least one of the
  values, each a declared option (`filter.not_an_option` otherwise). Multi-selects may be listed in `list.filter`.
- Computed columns may give a date; `add_months(date, int)` is in the expression subset.

## Who must follow

- People pages: show the new fields, the statuses and the computed values; split lists by mode or volunteer role with
  `{"field":"modes","op":"contains_any","values":["remote"]}`; show the five reasons on their fields. A reader
  without the contact fields sees them empty, never an error.
- Forms: send `engagement_months` 3, 6 or 12 and read `engagement_ends_on` back; send onboarding steps as dates.
- Translations: the five reasons, `field.individual.*` and `option.individual.*` (English given).
