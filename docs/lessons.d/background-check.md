| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| background-check-1 | Staff need `edit` to decide on a record, and `edit` also opens its plain update, so they could have rewritten what the person swore to | A record one person writes and another decides on has no plain update: the entry changes by a `subject_only` command | `only_the_tutor_writes_the_entry`; mutations `kppl-check-subject-only`, `kppl-check-no-plain-update` | 004 | enforced |
| background-check-2 | A free-text reason on a refusal would have kept what the check must not keep (a name, a number), in the record and in the trail | Reasons about sensitive documents are a closed list | review: `turn_down` has one input with `options` | 004 | review |
