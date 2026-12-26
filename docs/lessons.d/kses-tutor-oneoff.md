# Findings: kses/tutor-oneoff-session (k-tutor-oneoff-session: a tutor plans a session of their own remote pair)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| own-1 | A tutor who may plan for a pair would need the right to create sessions, and the general route then takes any pupil and any school | The pair is read with the tutor's own rights and must be theirs, live and remote; the session is then written by a declared principal with the pair's people, school and mode, and the body names none of them. No person gains the right to create | `a_pair_that_is_not_theirs_live_and_remote_is_refused`, `each_school_says_whether_its_tutors_plan`; mutations `own-session-*` | 021 | enforced |
| own-2 | Written by a principal that sees every session, a clash would name the pupil's sessions with others | A refusal met by a principal names only the records the caller sees, and counts the others | `a_planned_session_meets_every_check_and_a_clash_names_only_what_the_tutor_sees`; mutation `own-session-clash-as-seen` | 021 | enforced |
| own-3 | A principal's narrow policy was only ever asked for what the module writes, so widening it left every test green | What a declared principal may not write is tried as that principal, through the kernel, past the module's own checks | `the_planner_writes_remote_tutorials_of_active_remote_pairs_only`; mutations `own-session-planner-*` | 021 | enforced |
