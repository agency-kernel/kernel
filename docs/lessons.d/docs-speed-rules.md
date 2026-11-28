# Findings: docs/speed-rules

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| speed-1 | Review fixes waited for a second reviewer round even at tier 2, and two branches wrote to the same area (`crates/mod-occurrences`, `packs/tutoring`) at once, so merges queued and conflicted | One writer per area, set by the orchestrator; main merged right before hand-off; each fix carries a test shown failing without it; at tier 2, a fix after the one review round merges on green CI plus that evidence (tier 1 keeps its round-2 review) | Process rule in AGENTS.md "Working fast" and the tier table; the evidence is the author's before/after test output in the hand-off, checked at merge | - | planned |
