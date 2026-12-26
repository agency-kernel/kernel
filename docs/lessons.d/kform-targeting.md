# Findings: kform/screen-targeting

Same columns as [lessons.md](../lessons.md). Lane K-FORM, targeted screen changes (ADR 030).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-targeting-1 | While the branch waited, main gained a second reader of the tenant's screen document (the apps' live changes). Git merged both without a conflict: the apps would have applied an entry for one role to everyone | A document that gains a condition is settled on the server for its reader in one function, and every reader of the document goes through it; after a merge, look for new readers of what the branch changes | server `screen_overlays::a_change_for_a_target_reaches_only_its_readers_and_still_only_narrows` ("TARGET LIVE"); mutation kform-target-live | 030 | enforced |
