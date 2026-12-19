# Findings: uifix/period-open-close

Same columns as [lessons.md](../lessons.md). G-PCC-PW3 (#108): a school year stayed "planned" for good; its blueprint
let a user or a timer open and close it, but no command did and no timer was scheduled.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-poc-1 | `period.yaml` declared the transitions planned → open → closing → closed `by: [user, timer]`, but named no command for them and no timer moves a record's lifecycle, so nothing could leave "planned" | A transition a blueprint allows a user is reachable by a command, one state at a time; a transition left to a timer that is not built also gets a user command until the timer exists | `crates/server/tests/periods.rs` (`a_period_moves_from_planned_to_closed_by_its_commands`); `tests/mutations.d/period-open-close.yaml` | - | enforced |
