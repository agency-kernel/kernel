# Findings: kgap/ci-free-disk-2 (rev8 #768 NIT on tools/ci/free-disk.sh)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-ci-free-disk-2-1 | free-disk.sh removed toolsets when RUNNER_ENVIRONMENT was unset, so a person who ran it by hand on their own machine lost .NET and Android. | A CI script that deletes outside the checkout acts only when the runner names itself as the one it is for (`RUNNER_ENVIRONMENT=github-hosted`); unset means do nothing. | `tools/ci/selftest.py` "free-disk.sh with RUNNER_ENVIRONMENT=unset removes nothing" | 028 | proposed |
