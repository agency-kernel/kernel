# Findings: kgap/move-closed-day (k-move-closed-day, command checks)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-move-closed-day-1 | A session moved onto a holiday or a closed day of its site: a create and a series refused that day, but `move` is a generic blueprint command and the closed-day rule lived only in the module's create and series code, so each path that runs `move` (the edge, a bulk job, a cascade, a flow, a timer job) let it through | A rule a module owns about a generic command is a declared check (`checks:` on the command, provided by the entity's module with its principal), run by the kernel in the command's own session on the path every command ends in (`s_command`), as the declared principal only, through a unit that refuses writes; a declared check no module runs refuses the command and stops the server's start | `crates/kernel/src/tests/command_checks.rs` (one test per path, the principal, the reach, the unhandled check); `the_move_command_refuses_a_closed_day`; `a_command_check_is_its_modules_and_declared`; mutations `kgap-move-check-*` and `kgap-move-closed-day-*` | 047 | enforced |
