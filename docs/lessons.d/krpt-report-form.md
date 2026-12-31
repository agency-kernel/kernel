# Findings: krpt/report-form (the short form of a lesson's report)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-15 | An agency that changes its report form would have changed what the reports already open ask of their authors | The form is stamped on a report when it opens, from the agency's setting; what a hand-in asks, scores and locks follow the stamp, and a report without one keeps the form of its time | `a_new_report_takes_the_agencys_form_and_keeps_it`; mutations `report-form-*` | 004 | enforced |
| rpr-19 | A limit first put on a field that was already in use would have stopped the deploy at the first older row over it, for every agency, and some of those rows were signed and could not be shortened | A new limit on an existing field is a rule on what is written from now on, with its number in a setting, never a check over the rows there are | `a_new_report_takes_the_agencys_form_and_keeps_it`; mutations `report-form-three-at-most`, `report-form-limit-short-only` | none | enforced |
