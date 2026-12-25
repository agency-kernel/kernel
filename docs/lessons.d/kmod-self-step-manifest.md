# Findings: kmod/self-step-manifest

Same columns as [lessons.md](../lessons.md). Lane K-MOD, onboarding part 2 (ADR 032).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-onboarding-self-step-2 | A field a person sets themself through a module only must stay off every generic write, or a self edit records the step out of the journey's order | `self_update.module_fields`: at load, a field of a module-only command, in no create, update or edge list (an open list counts as naming it; a plain self-edit field is refused as not a plain update field) and in no ordinary command (the generic command route would set it), not an access attribute's field, not internal outside `self_view`; checked after the commands it reads; no person view takes `module_fields` | `a_self_update_module_field_is_a_module_only_commands_alone`; mutations `self-step-module-field-*` | 032 | enforced |
