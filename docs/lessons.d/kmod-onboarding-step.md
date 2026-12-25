# Findings: kmod/onboarding-step (ADR 032, part 2a: doing a step that writes only its date)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-onboarding-step-1 | A step's `by` was declared but checked on no write: staff could tick a person's acceptance, the person their own review | The module refuses a step by anyone it is not for before it writes: an acceptance is the record's own person acting as themself (its actor is the caller, the caller acts for no one), a review is anyone else the kernel lets edit. It writes through the subject's one module-only command for the step's date (checked at load), as the caller | `a_step_is_done_in_order_by_whom_it_is_for`, `a_guardian_acting_for_her_child_does_not_accept_her_own_rules`, `onboarding_refusals_at_load`; mutations `onboarding-acceptance-by-staff`, `onboarding-own-is-the-records-person`, `onboarding-own-is-acting-as-themself`, `onboarding-review-by-the-person` and `onboarding-step-without-its-command` | 032 | enforced |
| kmod-onboarding-step-2 | The lock order and the step kinds held only on read: a write could skip a step, redo one or tick a meeting that must be booked | A step is written only while it is `available` (every step it comes after done, itself not done), and only for a kind this route does; its day is the server's, never the client's | `a_step_is_done_in_order_by_whom_it_is_for`; mutations `onboarding-step-out-of-order`, `onboarding-step-done-twice` and `onboarding-meeting-ticked` | 032 | enforced |
