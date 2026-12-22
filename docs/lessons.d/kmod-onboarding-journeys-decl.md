# Findings: kmod/onboarding-journeys-decl (ADR 032, part 1a: journeys declared per audience)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-onboarding-journeys-decl-1 | Two branches in flight took ADR 031 (files, onboarding); the second added no README row, and its code citing "ADR 031" read as the files ADR | An ADR takes the next free number on main when it is pushed and adds its README row; a rebase that finds the number taken renumbers it and every citation | none yet: proposed fitness check that each `docs/decisions/NNN-*.md` number is unique and has a README row (review kmod #39) | 032 | open |
