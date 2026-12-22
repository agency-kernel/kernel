# Findings: kresp/g-uik-3

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-UIK-3 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-uik-3-1 | About 12 client lists show a stage pill under a status pill, an x/y counter pill and a letter avatar; the renderer drew the second line as muted text only and had no counter or avatar format | A cell's look is a registry format or a column prop, never page code: `counter` (pair via `range.to`), `avatar` (initials on a stable category tone, the name as text), `secondary_as` (format and tone map) for the second line; the text stays the registry's, for native, CSV and screen readers | e2e cells-uik3.spec.ts at 375, 768 and 1440 px, unit cell-formats-uik3.test.ts; mutations kresp-uik3-* | 012 | enforced |
