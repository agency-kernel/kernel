# Findings: kmod/profile-checks-* (ADR 032, #120: the profile checks at hand-in)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-profile-checks-load-1 | The profile checks read fields, an entity and settings by name: a typo or a changed blueprint would read nothing and pass every hand-in | The pack's `hand_in` block is checked at load: its journeys exist with an acceptance or a review and one subject, the subject's fields have their types and the two modes are distinct options of their field, the slot entity has the window shape, its offered value is an option of `kind` and its current value a state, and the hours, if named, are declared int settings | `onboarding_hand_in_checks_load`; mutations `profile-checks-load-window-shape`, `profile-checks-load-offered-option`, `profile-checks-load-mode-option`, `profile-checks-load-step-to-check-at`, `profile-checks-load-one-subject`, `profile-checks-load-programme-uuid` | 032 | enforced |
