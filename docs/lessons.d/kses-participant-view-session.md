# Findings: kses/participant-view-session

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Lane K-SES, tier 1 (access). Test `planning_server::whoever_takes_part_in_a_session_sees_it`; mutations
`participant-*` in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pvs-1 | A pupil or a tutor on the roster of a group session, and a referent who observes, could not see it: policies read a record's own columns, and a session holds one provider and one beneficiary. Messages to participants were refused for almost all of them | A record's people who stand in another entity's rows are an access attribute declared `through`; a policy asks `resource.participants in principal`, and never copies them onto the record | `whoever_takes_part_in_a_session_sees_it`; `a_through_attribute_is_checked`; `cedar_property` (SQL and Cedar agree with random rosters) | 004 | enforced |
| pvs-2 | The first draft put the lookup in the access map's `closures`; `reach` reads those as columns of org units, so a session would have been looked up in the org tree by its own id, and every member's records would have counted as outside a coordinator's units | A lookup that says who is on a record is kept apart from those that say where it sits (`AccessMap::people`, `AccessMap::closures`) | two fields, by construction: `reach` reads `closures` only | 004 | documented |
| pvs-3 | A field event's record holds its budget, and its attendees would have read it with the session | A permission given to participants names what it opens; a field event stays with its staff and provider until its budget can be masked | `whoever_takes_part_in_a_session_sees_it` | 004 | enforced |
