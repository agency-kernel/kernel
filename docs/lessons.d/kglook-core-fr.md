# Findings: lane KG-LOOK, kglook/core-fr

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-2 | kglook/core-fr (G-UX-3): the core pack shipped English only, so a French screen showed every refusal (stale record, missing field, no access) and every common field label in English, whatever the pack's own French | The core ships `packs/core/i18n/fr.yaml`, every English key with the same placeholders, in the English file's order; the completeness check covers it like any pack language | `crates/manifest/tests/core_fr.rs`, `crates/manifest/tests/i18n_complete.rs` | 012 | enforced |
