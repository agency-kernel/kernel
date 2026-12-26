# Contract vnext

Frozen by the merge queue (it numbers it when the branch lands).

## The reason a person left, by name

- `individual` gains `exit_reason_label`, read only: the name of the item `exit_reason_id` holds. Internal like the
  reason: null for a reader who may not see it.
- `ref_item` gains `person_kinds` (`tutor`, `learner`, `guardian`, `staff`), optional, in its create, its update and
  its filters: the people an item is for. Empty: everyone.
- `exit_reason_id` takes a reason that fits the person's `kind` and one of their `modes`; another is
  `field.ref_not_found`. Changing `kind` or `modes` under a reason that then no longer fits is
  `field.choice_outdated`; for a caller who may not see the reason, changing either is `field.hidden`.
- Follows: whoever offers the reasons sends the person's kind and modes, as the field's `source` says.
