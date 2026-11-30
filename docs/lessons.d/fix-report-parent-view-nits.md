# Findings: fix/report-parent-view-nits (review notes of kernel#66)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpvn-1 | After the assessment became internal, the reports screen still listed progress and the assessment and lacked the three messages: a parent saw blank columns and no message | A screen narrows per audience to what that audience reads: the page skeleton carries every field any role reads (overlays only narrow, never add), and an `audience: parent` overlay narrows the list and detail to the state, dates and messages and hides the forms and score rows | manifest `the_parent_report_screen_shows_only_what_families_read` (no internal field and no form on the parent's screen; staff keep the whole form); mutation `report-parent-screen-detail` | 004 | enforced |
| rpvn-2 | The `requires` probe ran on handed-in sections, whose summary is always written (hand_in requires it), so "the same answer whatever the summary holds" never met an empty summary; the staff write test still looped over the three old internal fields | A test of "the answer never varies with hidden data" puts the hidden field in each of its states (written and empty) where the command applies; a list of masked fields is one const, used by every test that checks it | `reports.rs::a_required_hidden_field_is_refused_like_any_hidden_read` (draft probe, one summary null), `staff_without_view_internal_learn_nothing_from_a_write` (`HIDDEN_FROM_FAMILIES`); mutation `requires-is-a-masked-read` | 004 | enforced |
