# Findings: test/automations-followups

Same columns as [lessons.md](../lessons.md). Follow-ups of the tier-1 review of feat/automations-timers (round 3,
findings F10 and F11). Tests only.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| afu-1 | (review F10) The guard that skips a job on a zone change only when its replacement exists (`plan_replacement` returning true) had no test: always skipping survived | A re-plan whose replacement key is held by a dead job plans nothing live, so the current job stays pending | `a_replan_onto_a_dead_key_keeps_the_current_job`; mutation `replan-skips-only-when-replaced` (ignore the result and always skip) | 008 | enforced |
| afu-2 | (review F11) With the chain-depth increment removed, the cycle test hung in `drain` instead of failing | Any loop in a test helper has a bound and fails when it is reached: the automation tests drain through a helper bounded at `MAX_ROUNDS` | `a_cycle_of_automations_stops_at_the_platform_depth` fails with "drain did not finish in 50 rounds"; mutation `chain-depth-increment` | 023 | enforced |
| afu-3 | A mutation's `fails_with` written with `\d` never matched: the runner greps with POSIX ERE, so a caught mutation was reported "failed otherwise" | `fails_with` patterns use POSIX ERE classes (`[0-9]`, not `\d`) | The runner's own result for `chain-depth-increment` (reported caught only with `[0-9]+`) | 023 | enforced |
