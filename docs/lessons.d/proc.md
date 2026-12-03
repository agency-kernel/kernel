# Findings: proc (pipeline fixes)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| proc-wd-1 | The flow watchdog never ran: its job was gated on `AP_RUNS_ON` (a self-hosted runner), the variable was unset, and every scheduled run was "skipped" without anyone noticing. The repository is now public, where hosted minutes are free and a self-hosted runner must never be attached | A scheduled check of a public repository runs on a GitHub-hosted runner, ungated, so it cannot be silently skipped by an unset variable; supersedes mq-watch-3 | `tools/ci/selftest.py` "routing", `HOSTED_ONLY`: watchdog.yml must be `runs-on: ubuntu-latest` with no `AP_RUNS_ON` gate; planted routed runs-on, gated self-hosted form, `!AP_RUNS_ON` gate and `[self-hosted, ap]` label each fail; `tools/watchdog/test_watchdog.py` `Workflow`: every 15 minutes, hosted, no `AP_RUNS_ON` | 028 | enforced |
