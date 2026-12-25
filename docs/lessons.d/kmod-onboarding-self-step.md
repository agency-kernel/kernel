# Findings: kmod/onboarding-self-step

Same columns as [lessons.md](../lessons.md). Lane K-MOD, onboarding part 2 (ADR 032).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-onboarding-self-step-1 | A person's onboarding acceptance is theirs alone, but the module's step command checked `edit`, which a person does not have on their own record: the acceptance could only be recorded by staff, or through a write as the system, which Cedar no longer judges | A module-only command that sets only the row's own person's self-edit fields (`self_update.fields` and `module_fields`, as this call sets them), the person acting as themself, runs under the self edit's grant through the one `update_residual`. Any other command, a staff date in the same call, a guardian and someone acting for them need `edit` | `the_step_command_takes_the_persons_own_acceptance_alone`; mutations `self-step-grant-*` | 032 | enforced |
