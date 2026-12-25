# Contract vnext

Frozen by the merge queue from v188 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## Three refusal codes (G-PCC-OPTION-FIELDS, k-reason-detail)

- `engagement.end_detail_required` (422, new): a pair ends for a reason of the agency's list that asks for a detail
  (`needs_detail` of the option value, false until the agency says so) with no `detail`.
- `occurrence.cancel_detail_required` (422, as before) is now asked for by that same answer of the value, no longer by
  its code `other`. The closed reason `other` is refused as before.
- Follows: nobody has to. A page that sends `reason_id` shows these like any other refusal of a field.
