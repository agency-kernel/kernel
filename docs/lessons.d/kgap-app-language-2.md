# Findings: kgap/app-language-2

Same columns as [lessons.md](../lessons.md). Lane K-GAP, f-app-language part 2 of 3.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-app-language-2 | An agency could offer [fr] while its default stayed en: no config key could depend on another key's value, so the read had to repair it. The read of its languages had no test that a caller the pack does not permit is refused (rev1 #260). | A key whose value must be one of another key's list declares `member_of`. Load and every tenant write check it over the values the write leaves: the settings (after the version check), a draft's save and its publish, a restore, and the kernel's setter; an org unit's key may not declare it. A kernel read gated by Cedar has a test that the unpermitted caller gets 403. | `crates/server/tests/languages.rs`, `crates/manifest/src/tests.rs::member_of_names_a_text_list_and_the_default_is_a_member`; mutations kgap-app-language-fail-closed, -member-settings, -member-draft-save, -member-draft-publish, -member-setter, -member-load, -member-restore, -member-after-version, -member-unit-scope | 011 | enforced |
