# Contract vnext

Frozen by the merge queue from v188 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Two refusal codes (G-PCC-OPTION-FIELDS)

- `occurrence.cancel_detail_required` (422): a session is cancelled for the agency's own reason `other` with no
  `detail`. The closed reason `other` is refused as before.
- `session_feedback.too_many_useful` (422): more than three values in `most_useful_ids`.
- Follows: nobody has to. A page that sends `reason_id` to `cancel`, or `most_useful_ids`, shows these like any other
  refusal of a field. The old inputs work as before.
