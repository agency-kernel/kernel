# Lessons of a school named to its tutors and pupils

Same columns as [lessons.md](../lessons.md). Lane K-PPL, k-own-school-name.

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| own-school-1 | A tutor's and a pupil's own entry held the id of their school and no name, since neither read any unit | Who may know only the name of a record reads it as a summary, on the rows that are theirs; a label read as the kernel would name it to every reader of the row that points at it | `a_tutor_and_a_pupil_read_the_name_of_their_own_school_only`; mutations `kppl-own-school-*` | 004 | enforced |
| own-school-2 | One right to a name took every filter of the schools list from a coordinator who also tutors: a list with one summary row refused every other field, whoever asked | A right added to a role is tried on a person who holds a wider role too, at the same place and at another; where a summary stands beside rows read in full, the record says whether a filter refuses or sets the summary rows aside (`access.summary_beside`) | `a_coordinator_who_tutors_still_filters_their_schools`; mutations `kppl-own-school-beside*` | 004 | enforced |
