# Findings: ksrc/shared-period

Same columns as [lessons.md](../lessons.md). Lane K-SRC, factory "figures".

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-sp-1 | Tiles that share one count read it once, so a dashboard's period control could not move them. | A period names the shared count, never each tile, so no tile of it can be forgotten; a count and a block may not share a name, because one of them would silently be the one narrowed. | `test/unit/timeframe.test.ts`, `test/e2e/timeframe.spec.ts`; mutations `shared-count-in-the-period`, `shared-count-target-kept`, `shared-count-one-name` | 039 | enforced |
