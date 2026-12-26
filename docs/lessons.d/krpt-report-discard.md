# Findings: krpt/report-discard (staff delete a report)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-10 | A deleted report was first hidden from its author by a `forbid` that read the author, an internal field: refused at load, since the answer would tell a value its reader may not see | A state that hides a record is left out of the permit that names an internal field, and forbidden to the readers named by an open one; the command that sets it is staff's, listed, never on one's own and never once validated. What other flows still write on its rows (people taken off a session) stays open: a state nothing leaves must not lock them | `staff_delete_a_report_before_it_is_validated`, `people_join_and_leave_a_session_whose_report_was_deleted`; mutations `report-deleted-hidden-*`, `report-delete-*`, `report-deleted-frees-the-roster`, `report-deleted-not-scored` | 004 | enforced |
