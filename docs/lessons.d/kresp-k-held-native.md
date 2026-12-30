# Findings: kresp/k-held-native

Same columns as [lessons.md](../lessons.md). Lane K-RESP, a follow-up of kresp/k-filter-served found by a reviewer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-held-native-1 | Mutation kresp-fs-held-native survived on main: its test, the native read-model one, drew the default "adult" from the field's own closed list, as no values were read there, so it passed with `held(v)` dropped from `optionsOf`. | A test of a value drawn because the widget holds it reads values that leave that value out, so the held path is the only one that can draw it; a test whose value also comes from another source proves nothing about the held one. | `SERVED native 375: a default that no row holds is still drawn, pressed, next to the values in use`; mutation kresp-fs-held-native now runs it | 039 | test |
