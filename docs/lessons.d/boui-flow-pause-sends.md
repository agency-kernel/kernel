# Findings: boui/flow-pause-sends

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-70 | The console offered a pause on every automatic message, though the settings refuse to pause a flow that always runs (`config.flow_always_runs`), and it could not tell a flow that sends nothing (a command only) from one that sends. | A setting the server refuses for an entry is not offered for it: the read route says, per entry, what may be set (`can_pause`) and what the entry does (`sends`), from the live version, and the page follows it. | `crates/server/tests/settings_automations.rs`; mutations `tests/mutations.d/boui-flow-pause-sends.yaml` (2) | ADR 008 amendment of 22 Dec, point 5 | open |
