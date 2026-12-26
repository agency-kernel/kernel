# Contract vnext

Frozen by the merge queue from v225 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Manifest: a cascade may be an `assign` (`field`, `from`, `when`) with `on_set`: when a write changes one of the `on_set` fields,
  a field of the related records points at the record the relation `from` finds.
- A pair's referent, named at its create or by `engagement.change_referent`, becomes `managed_by` of the pair's provider and
  beneficiary in the same unit of work. No route changes.

## Who must follow

- Nobody.
