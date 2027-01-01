# Findings: krpt/report-ratings (a meeting rated by its participants)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-24 | A rating row opened beside a report did not follow what happened to its session: a person taken off could still rate, a withheld or archived session's ratings stayed open, a substitute could rate the meeting they ran | A row opened beside a report follows the roster by the pack's own commands (`take_off`, `put_back`), is locked and hidden with its session, and is asked of nobody who writes the report | `a_meetings_rating_follows_its_session`, `a_meetings_ratings_are_read_by_its_staff_alone`; mutations `rating-*` in `krpt-session-ratings.yaml` | 004 | enforced |
