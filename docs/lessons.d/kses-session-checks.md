# Findings: kses/session-checks (k-session-states, part 2)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `crates/server/tests/session_checks.rs`; mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| schk-1 | A session under way could be cancelled, which hid who had come | A session is cancelled before its start only, a remote one in its join window included; one that started ends as its attendance says | `a_session_is_cancelled_only_before_it_starts` | 018 | enforced |
| schk-2 | A session could be entered for any past day | A one-off is entered back to `occurrence.entry_back_days` whole local days at its site (a ceiling); a series only plans ahead | `a_session_is_entered_back_to_the_agencys_days` | 024 | enforced |
| schk-3 | A room too small was only reported by the preview of a new session | `occurrence.room_seats_policy` says warn or refuse, asked wherever a session gets its room, its places or a participant. The series route first read the seated roles from the wrong blueprint, so its roster counted nobody; places edited with a title went unchecked; someone added to a part of a joint session was counted in that part alone. One count now serves every route of a session, and the test names each route | `a_room_too_small_warns_or_refuses_as_the_agency_says` | 024 | enforced, except two people added at the same instant to the last seat |
