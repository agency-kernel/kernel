---
name: ship-branch
description: Hand a finished branch over for review and merge in this repo - self-review, lessons file, merge of main, tests, mutation run, leak check, push, pull request from the template, short report. Use when your branch's goal is done, when asked to "ship", "hand off", "open the PR", or before reporting a branch as ready.
---

# Ship a branch

Goal: the reviewer and the orchestrator can act at once, with nothing to wait for or ask.

1. **Tier.** Pick it from AGENTS.md "Review tiers". Any file under `crates/kernel`, `crates/kernel-api`, a
   migration, an access translator, token handling or the outbox makes it tier 1.
2. **Self-review** your diff (`git diff origin/main...HEAD`) as a stranger would, against AGENTS.md,
   `docs/guards.md` and `docs/lessons.md`. Look for:
   - tenant or scope leaks; a refusal that reveals what exists (403 where 404 is due);
   - fail-open paths (an error that allows instead of refusing);
   - tests that pass with the protection removed;
   - hard-coded names, limits, statuses or roles that config owns;
   - claims (performance, isolation) without a test or measurement.
   Fix what you find before going on.
3. **Lessons.** Every finding and surprise is a row in `docs/lessons.d/<branch-slug>.md` (same columns as
   `docs/lessons.md`; ids `<slug>-1`, ...). Status `enforced` only when its check exists and fails without the fix.
4. **Mutations (tier 1).** One entry per protection in your area's `tests/mutations.d/<area>.yaml` (skill `add-mutation`); run each with
   `scripts/mutate.sh --only <id>` and confirm it is caught for the `fails_with` reason.
5. **Merge main**: `git fetch origin && git merge origin/main`. Resolve conflicts keeping both sides' intent; never
   force-push, never rebase a pushed branch.
6. **Checks**, in this order, smallest first:
   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace --all-features 2>&1 | tail -40
   python3 tools/leak-check/check.py --range origin/main...HEAD
   ```
   Scale runs only when the branch claims performance (AGENTS.md "Test sizes").
7. **Push** `git push -u origin <branch>` and open the PR with `gh pr create --fill-first` and the body from
   `.github/pull_request_template.md`, every box answered. End the body with the Claude Code footer.
8. **Report** in five lines or fewer: branch, head SHA, tier, PR link, what was left out. The orchestrator reads only
   this.

Do not merge. Do not request a review from people; the orchestrator starts the independent reviewer.
