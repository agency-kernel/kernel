# Findings: kgap/command-no-lifecycle

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row k-command-no-lifecycle.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-command-no-lifecycle-1 | A module's step that only writes fields (a person's onboarding step date) had no command to go through: every command had to move a state, and a blueprint without a lifecycle had none. So the dates stayed generic create and update fields, and anyone who could edit a person could record a consent or a review for them alone | A `module_only` command with neither `from` nor `to`, on a blueprint without a lifecycle, writes only its `fields` and `set`, with every other command check. A blueprint with a lifecycle moves a state with every command. A module's step dates are that command's fields, never a generic create or update field | manifest tests::a_command_without_a_state_is_a_modules_on_a_blueprint_without_a_lifecycle; server people::the_onboarding_step_dates_are_written_only_by_the_modules_command (create, update and command edges refused; only its own fields; edit access; the row flag); mutations kgap-command-step-dates-not-updatable, -stateless-is-module-only, -stateless-flag | 018, 032 | enforced |
