# Findings: kconn/copies

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-account-delete.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| copies-1 | What was stored to answer a repeat was never deleted: each command sent with a key left a whole record under its sender, and each import left its file of people | A copy kept for a repeat goes when no repeat can need it; what must still be compared is kept as a digest | `an_ended_import_keeps_nobody`, `t6_move_replay_key_answers_the_first_result_once`; mutations `copies-*` | 048 | enforced |
| copies-2 | A digest of stored json did not match the same request sent again: the database orders the keys its own way | Json is put in one order of keys before it is hashed or compared as text | `an_ended_import_keeps_nobody` | 048 | enforced |
| copies-3 | The audit log can never be changed, and the row of a new agency held its first administrator's email, readable by every later admin | What can never be taken back holds no person: an id or a setting's key, never an email or a name; the field for a reason says so | `every reason the audit log keeps asks to mention nobody, in both languages`, `the_invited_person_alone_becomes_the_first_administrator`, `the_audit_migration_takes_the_email_out_of_old_rows`; mutations `copies-audit-*` | 048 | enforced |
| copies-4 | A rule for every final state, and for typed inputs as well as fields, was held by a test of one state and of fields only: both others could be removed unseen | A test of a rule that says "each" or "whichever" goes through each of them | `an_ended_bulk_change_keeps_nothing_typed`, mutations `copies-dead-too`, `copies-skipped-too`, `copies-inputs-too` | 048 | enforced |
| copies-5 | A list of fields typed by hand in a test left two reason fields out, and one unreadable row stopped a clean-up for its whole agency | A test reads its list from the pages; a round goes on past the row it cannot read and says so at the end | `every reason the audit log keeps asks to mention nobody`, `an_unreadable_job_does_not_keep_the_others` | 048 | enforced |
| copies-6 | The clean-up can delete an expired key between two statements of the command that takes it over, and no test held that the command then starts again | A new clean-up has a test of the row that goes while someone is about to use it | `t6_an_expired_key_purged_meanwhile_is_taken_anew`; mutation `copies-key-gone-meanwhile` | 048 | enforced |
