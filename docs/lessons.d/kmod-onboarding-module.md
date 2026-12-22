# Findings: kmod/onboarding-module (ADR 032, part 1b: the onboarding module derives a person's dossier)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-onboarding-module-1 | Onboarding status kept as its own field can disagree with the dates the staff types (a validation day set with the status still "to validate") | Derive step states and the dossier status on read from the dates alone: completed when set, locked while an earlier step in `after` is not done, status the first ordered rule that holds | `steps_lock_in_order_and_the_status_follows_the_precedence`; mutations `onboarding-steps-lock-in-order`, `onboarding-status-first-rule-wins` | 031 | enforced |
