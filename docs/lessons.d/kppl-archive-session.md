# Findings: archiving someone with a session to come (k-people-rules-2)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| archive-session-1 | A person was archived, and their access closed, while a session under way or to come still counted on them; only their erase was refused | What refuses an erase because someone waits for the person refuses the archive too, asked by the kernel whoever writes the status | `no_one_is_archived_with_a_session_to_come`; mutations `kppl-archive-*` | 048 | enforced |
| archive-session-2 | Archiving and unlinking a person in one write, linking an archived record to them, or creating it archived closed the same access unasked | A refusal about whom a record names is asked on a create too, and of whom it named before the write | `an_archive_is_asked_whatever_writes_it`; mutations `kppl-archive-unlinked`, `-linked`, `-created`, `-again` | 048 | enforced |
