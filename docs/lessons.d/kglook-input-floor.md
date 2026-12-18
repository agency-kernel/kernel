# Findings: lane KG-LOOK, kglook/bundle-3 (G-THEME-12)

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-9 | kglook/bundle-3 (G-THEME-12): the resolver named a pointer and a touch body floor (14, 16), but the validator applied the touch one to every value and nothing said which size class is which input, so a desktop layout could not take the 14px body the rehearsals asked for | A size class's input class is declared in the resolver (`constraints.input`); a value reaching every size class keeps the strictest floor, and a native build, touch at every size, refuses the pointer floor and draws text at the touch floor at least | `test/unit/theme-input-floor.test.ts` | 012 | enforced |
