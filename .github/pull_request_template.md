## What this does

<!-- One or two sentences on the behaviour, for the code, not for the process. -->

## Tier

<!-- 1 Core / 2 Features / 3 Docs and prototypes (AGENTS.md "Review tiers"). Name the tier-1 paths touched, if any. -->

## Checks

- [ ] Self-review against AGENTS.md, docs/guards.md and docs/lessons.md
- [ ] Findings logged in `docs/lessons.d/<branch-slug>.md`, each with the check that fails without the fix
- [ ] Tier 1: one mutation per protection in `tests/mutations.d/<area>.yaml` (with `fails_with`), run and caught
- [ ] origin/main merged in within the last hour, `cargo test --workspace --all-features` green
- [ ] `python3 tools/leak-check/check.py --range origin/main...HEAD` clean

## Not done / follow-ups

<!-- What is left out on purpose, and where it is tracked. -->
