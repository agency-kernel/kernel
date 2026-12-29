# Contract vnext

Not numbered yet: the merge queue numbers it when the branch lands. Changed: `surface.txt`.

## What changed

- `to: <state>` on a way of the block closes the record as soon as the person's access closes. `person_status` takes a
  required `erase: { to, to_come }`: the closed value an erase sets, and the records still ahead that refuse it.
- A request to erase a person has new reasons, all 409: `erase.started`, `erase.asked_twice`, `erase.record_moved`,
  `erase.not_asked`, `erase.not_held`, `erase.only_guardian` and the pack's `individual.erase_open_session`; new setting
  `people.erase_wait_days` (14, 1 to 30).

## Who must follow

Pack authors, external packs included: a pack with a `person_status` adds its `erase`.
