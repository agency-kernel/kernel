# Findings: kgocc/create-preview-checks

Same columns as [lessons.md](../lessons.md). Planning checks before saving a session (G-PCB-5).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgocc-create-preview-1 | A preview that reads a person's availability could tell a planner about windows they may not read (another site's exceptions) | The preview's checks read each person's windows and the room with the caller's own context, in the caller's agency only: a window the caller cannot read counts as not declared; a list past the read cap (`occurrence.related_read_max`) reads as unknown (fail closed). They only warn: a clash still refuses the preview as the save (`occurrence.conflict`) | `planning_server.rs` `the_create_preview_reports_each_persons_availability`, `the_create_preview_checks_the_room_and_proposals_name_their_tutor`; `checks.rs` unit tests; mutation `preview-windows-caller-view` | 004 | enforced |
