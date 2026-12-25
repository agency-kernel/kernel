# Findings: kses/retired-items (k-retired-items-refused: a retired level, subject or specialty is planned with no more)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| reti-1 | "Only active items" on a session would have stopped every running series whose item was retired: its next sessions, its extension and a split are all new rows | A row generated from another record takes that record's values as they are; only a person's own choice is asked to be live, and the field that says "generated" is one no caller can set | `a_retired_item_is_refused_to_new_plans_and_kept_by_a_running_series`, `a_field_source_is_checked_at_load`; mutations `retired-refused`, `retired-kept-by-series`, `retired-later-change`, `retired-module-only` | 035 | enforced |
