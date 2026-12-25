# Findings: kses/holidays-close-days (k-holidays-close-days: the holidays a manager enters close their days)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| hol-1 | Managers entered holidays on a page and sessions were planned on them: planning read a setting beside, and nothing told the two apart | What a person enters as closed is closed for every session planned, moved within its series or extended (not the `move` command, whose rules read no setting: a row of its own); what decides it is read as a declared principal, so a planner who cannot read the unit above meets the same days | `holidays_close_the_days_of_the_sites_they_cover`; mutations `holidays-line`, `holidays-zone`, `holidays-archived`, `holidays-each-year`, `holidays-reader`, `holidays-single`, `holidays-every-page` | 021 | enforced |
| hol-2 | A recurring holiday over New Year, compared by month and day, ends before it starts | A recurring span is moved whole, year by year | `a_holiday_closes_its_days_each_year`; mutations `holidays-over-new-year`, `holidays-once` | 021 | enforced |
| hol-3 | The calendar is read as a principal that sees every school, before anyone asked whether the caller may plan there: on a holiday a hidden school answered "closed", an unknown one "not found" | What a declared principal found is told only once the caller's own write was tried and rolled back | `a_holiday_does_not_tell_a_hidden_school_from_an_unknown_one`; mutations `holidays-hidden-school-session`, `holidays-hidden-school-series` | 021 | enforced |
