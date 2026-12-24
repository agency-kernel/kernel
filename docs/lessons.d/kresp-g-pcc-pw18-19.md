# Findings: kresp/g-pcc-pw18-19

Same columns as [lessons.md](../lessons.md). Lane K-RESP, G-PCC-PW18 (a phone's long title pushes the bell down) and G-PCC-PW19 (the rail's group names cut off).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kresp-g-pcc-pw18-19-1 | The fix that let a long title give way in the top bar was scoped from a medium window up, so on a phone the title took the whole row and the bell and user menu dropped under it. In the rail (79 px buttons) a group name sat beside its chevron with 61 px left: « Paramètres » (80 px) and « Configuration » (95 px) were cut | A layout fix for long text holds at every size class, the smallest included, or says why not; a test checks it at 320 and 375 px. A narrow column (the rail) gives its text the whole width (secondary marks go under it) and lets a long word break, hyphenated in the page's language, rather than cut it; a test forces the longest real label | e2e topbar-rail-fit.spec.ts (PW18 at 320 and 375; PW19 at 768 in fr and en, keyboard); mutations kresp-pw18-title-gives-way-on-phone, kresp-pw19-group-name-breaks | - | enforced |
