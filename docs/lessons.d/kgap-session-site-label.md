# Findings: kgap/session-site-label

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-session-site-label (G61, narrow).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-session-site-label-1 | A session's school name was a lookup under the reader's own view of units, so a tutor, who may not read the school, read no name on the sessions they deliver. Pairs already named their school for their tutor (G-PCB-17). | A label a reader needs to make sense of a record they can open reads as the kernel (`read: kernel`): the target's display only, which validation keeps within its access.summary. Never a widening of the reader's access to the target. | `crates/server/tests/planning_server.rs` a_tutor_reads_the_school_name_of_the_sessions_they_deliver (the name, no unit record, no unit in a list); mutation kgap-session-site-label-read-kernel | none | enforced |
