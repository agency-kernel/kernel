# Findings: kgap/app-language-1

Same columns as [lessons.md](../lessons.md). Lane K-GAP, f-app-language part 1 of 3.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-app-language-1 | The apps took their language only from `?locale=`. An agency could not say which languages it offers, and its settings are readable by its admins only, so the apps had no way to learn them. | A setting every member's app needs is read through its own kernel entity (`Languages`), with a pack permit for the agency's members, never by widening the settings read. What the read answers is safe on its own: a default the agency does not offer gives way to the first offered. | `crates/server/tests/languages.rs`; mutations kgap-app-language-members-read, kgap-app-language-default-offered | 024 | enforced |
