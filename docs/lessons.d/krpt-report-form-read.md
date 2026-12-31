# Findings: krpt/report-form-read (who reads a report on the short form)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-16 | Two narrower readers of one report read different parts of it: the pupil what it says of the lesson, a guardian the message alone, neither the note for staff | A record's own person reads internal fields through `self_view` alone, by a permit of their own that names the form and the state, and as staff of the place too they read their own as its person; a form asks nothing it refuses, and refuses the answers it does not hold, and a search matches a masked field as its reader sees it | `a_pupil_reads_their_own_short_report_and_never_the_staff_note`; mutations `pupil-report-*`, `self-view-search-masked` | 004 | enforced |
