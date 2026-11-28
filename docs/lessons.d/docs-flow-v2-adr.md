# Findings: docs/flow-v2-adr

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| flow-1 | On 27 Nov a stale merge ref turned main red, a docs conflict on update-branch stalled the line about 25 min, and a mutation entry went stale after a ci.yml edit and was caught only by the slow mutate job | Speed-ups first (AGENTS.md): a fix that removes waiting or a recurring failure comes before the next feature step; the second time a problem hits, make the permanent fix | Review checklist: every hand-off names what made it wait and the change that stops it | 028 | planned |
| flow-2 | A rebuild of an existing app that follows its code layout copies its coupling (one dependency cycle of about 30 modules, direct mail calls) | AGENTS.md rule 6: rebuild behaviour, not structure; guard GK9 | GK9's proposed checks: `mod-*` never uses the channel or video port traits; a pack DAG check once packs have `requires:`; until then each pack PR states what it keeps and what coupling it drops | 001, 010, 018, 020 | design-only |
