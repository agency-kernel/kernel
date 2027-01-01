# Findings: kresp/k-held-native

Same columns as [lessons.md](../lessons.md). Lane K-RESP, a follow-up of kresp/k-filter-served found by a reviewer.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-k-held-native-1 | Mutation kresp-fs-held-native survived on main: its test, the native read-model one, checked for the default "adult" at once: until the values are read the panel draws the field's own closed list, which holds "adult" too, so the check was already true before the answer and passed with `held(v)` dropped from `optionsOf`. | A check that is already true before the answer arrives proves nothing: wait first for something only the answer brings (here the whole list of choices, shorter than the closed one). | `SERVED native 375: a default that no row holds is still drawn, pressed, next to the values in use`; mutation kresp-fs-held-native now runs it | 039 | test |
