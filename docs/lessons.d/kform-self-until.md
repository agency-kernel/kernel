# Findings: kform/self-until

Same columns as [lessons.md](../lessons.md). Lane K-FORM, the person's own fields on a screen.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-self-until-1 | A pack made more fields the person's own for a while (`self_update.until`); the screen compiler read them as always theirs, so an edit form would open a field on the row's `self_update` flag and be refused, and its two unit tests went red on main: a change of a pack file alone does not run them before it lands | Who changes a declaration of a blueprint runs the screen's unit tests too: the compiler reads the same file | `self-profile.test.ts` (G89); mutation ui-self-profile-until | 004 | enforced |
