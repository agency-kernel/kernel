# Findings: uifix/fr-labels

Same columns as [lessons.md](../lessons.md). G-PCA-11: French labels.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-fr-1 | The tutoring pack's fr.yaml lacked 118 of en.yaml's keys (people's fields, states and options, reference items, programmes, occurrence fields); the kernel falls back to English per key by design, so nothing failed and the French demo showed "Suspended", "Female", "Active", "Draft", "In person" | Every language a pack ships names every key of its en.yaml and only those; the per-key English fallback stays for packs outside this repository, but a shipped language is complete. Gender options are neutral adjectives (Féminin, Masculin), as the field holds adults and children alike | `crates/manifest/tests/i18n_complete.rs` (every pack, every language); mutation `i18n-complete-fr` | - | enforced |
