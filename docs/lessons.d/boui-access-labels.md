# Findings: boui/k-access-labels

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-50 | The role label key was first written as `option.membership.role.<role>`, a pack's entity name in server code; fitness H1 refused it | The edge reaches a pack's table through the kernel's own constant (`kernel::MEMBERSHIPS`) and the blueprint for that table, never by an entity name | fitness H1; mutation boui-access-role-source | | done |
| boui-51 | Every name had a label in the tutoring pack, so the live answer never showed the `null` path, and a mutation of the unlabelled list would have survived | When a fallback never shows in the fixture world, test it as a pure function with a name that has no source | settings_access.rs `a_name_without_a_source_answers_null_and_is_listed`; mutations boui-access-label-no-source-null, boui-access-unlabelled-list | | done |
