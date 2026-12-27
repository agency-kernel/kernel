# Contract vnext

Frozen by the merge queue from v255 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `site_contact.function_id`, from the agency's option list `contact_function`, with `function_label` and `function_code`.
  `job_title` is its "Other": both at once is refused with 422 `field.other_with_choice`.
- `site_profile.priority_network_id` and `sector_id`, from the lists `priority_network` and `school_sector`, with their
  label and code; `calendar_type` (`none`, `weekly`, `ab`); `backdating_days` goes up to 365 (it was 60).
- `option_value.contact_count`: the contacts with this function that the reader can see. Two live values of a list no
  longer share a label: 409 `option_value.label_taken` on a create, a rename and a reactivation.

## Who must follow

Nobody has to. A screen that edits option lists shows the new refusal.
