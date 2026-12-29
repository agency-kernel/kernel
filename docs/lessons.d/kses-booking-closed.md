# Findings: kses/booking-closed-records

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bclosed-1 | The kernel takes the roles of a closed record from whoever signs in, but booking reads the memberships itself, so someone with a second role kept the meetings of the role they had lost, and was invited to them | A module that reads `memberships` for who may do something also drops the roles that `access.person_status` closes, for everyone it reads, not the caller alone | `a_closed_record_books_nothing`; mutations `booking-closed-record`, `booking-one-live-record` | 004 | enforced |
