# Findings: kvid/x-pr-security-in-queue

Same columns as [lessons.md](../lessons.md). Row x-pr-security-in-queue (orch #75): the UI security suite runs in the
merge queue, not on every pull request. Code in `tools/ci/s4_security.py`, `tools/ci/changes.py` and
`.github/workflows/s4-checks.yml`; cases in `tools/ci/selftest.py` "s4 security"; mutations in
`tests/mutations.d/tool-ci.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| xpsq-1 | Every pull request touching the renderer or the packs ran the 13 UI security jobs (about 160 runner minutes), and the queue ran them again on the merge it landed; 77 of the last 100 pull request runs passed, none failed, and they held the runners the queue waited for | A check the merge queue runs on the merge it lands runs on a pull request only when the pull request changes the check itself or how CI runs it; the queue's run, merge_group and a push to main always run it, and a diff that cannot be read runs it (fail closed) | `tools/ci/selftest.py` "s4 security": the gate on file lists and on real merges, the job condition for the queue, merge_group, main and a dispatch, each with a planted break | - | done |
| xpsq-2 | A called workflow whose jobs were skipped reports success to its caller, so a skipped or cancelled security job inside the queue's s4 run would read as a pass | A job that a gate may skip has a verdict job (`always()`) that fails unless it passed or the gate skipped it where skipping is allowed; the caller reads the verdict, not the absence of a failure | `tools/ci/selftest.py` "s4 security" (3): the verdict table, its wiring, the script's exit codes; mutation `ci-s4-verdict-skip-is-not-pass` | - | done |
