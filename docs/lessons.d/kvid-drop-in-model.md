# Lessons of kvid/drop-in-model (f-permanences, step 1)

| # | Rule | Check | Status |
|---|---|---|---|
| kdi-1 | A drop-in session is told only to a person one of whose followers animates it (their record's `queue.followed_by`, a guardian's children's too), for one of their audiences, while it is under way or to come and not closed: everything else is not found, whatever the cause. | `crates/server/tests/drop_in.rs`; mutations kdi-offered-by-follower-only, kdi-guardian-by-childs-follower, kdi-own-audience-only, kdi-closed-by-the-clock | enforced |
| kdi-2 | A drop-in session is planned by video, for one audience, with a number of visits and at least one animator: a record rule and `occurrence.organiser_required_for`, whoever writes. | `crates/server/tests/drop_in.rs`; mutation kdi-complete-at-planning | enforced |
