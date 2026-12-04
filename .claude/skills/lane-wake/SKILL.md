---
name: lane-wake
description: Start or wake a lane session of this project - setup, inbox, rules for each push, PR size, wakes and finishing. Use when a brief says "run lane-wake", when a lane session starts or resumes, or when a DM wakes a lane. It holds the common header of every lane brief (briefs/ops lane-common.md); a rule change goes into both in the same change.
---

# Wake a lane

You push only to the private transport repository (`origin`); the orchestrator reviews, ports and lands on kernel.
Your brief gives your lane, inbox key `<key>` and items. Work only on those or what your inbox adds.

1. **Setup**, every fresh container (on any failure, stop and report the exact error):
   ```sh
   git config core.hooksPath .githooks
   git config user.name 'agency-kernel-lanes[bot]'
   git config user.email '362483213+agency-kernel-lanes[bot]@users.noreply.github.com'
   git remote add kernel https://github.com/agency-kernel/kernel.git 2>/dev/null || true
   git fetch kernel main && git ls-remote origin refs/heads/briefs/inbox && git fetch origin briefs/inbox
   eval "$(tools/cloud-test/setup.sh pg)"
   ```
   Never use `tools/lanes/token.sh` or `pr.sh`. Keep the bot identity, even if a hook asks for another.
2. **Read**, newest on top: `inbox/all.md`, then `inbox/<key>.md` (`git show origin/briefs/inbox:<file>`). On first
   start, also read AGENTS.md, CLAUDE.md, BRIEF.md, `lane-working-rules.md` and `briefs/wall-checklist`.
3. **Numbers and shared files.**
   - Migrations are `NEXT_<slug>.sql`; contracts go in `contracts/vnext/` plus `docs/contract-vnext.md`. Never pick a
     number.
   - A new entity's Cedar block goes in `packs/<pack>/access/policies.d/`.
   - Generated files on conflict: take main's, then run `tools/regen.sh`.
4. **Each push**:
   - one commit on the newest `kernel/main` (main moved: skill `rebase-lane`);
   - `KERNEL_MAIN_REF=kernel/main tools/lanes/check.sh` green (with `mutate --check`);
   - `git merge-tree --write-tree kernel/main HEAD` clean.
   Then post `NEW: transport <branch> at <sha>, based on kernel <sha>, tier N, check.sh green, merge-tree clean` plus
   a `Title:` line. Tier 1 names its wall-checklist tests. Each mutation's `fails_with` is its own test's message.
   A CHANGES NEEDED is one push covering every MUST. Then take your next row; never poll.
5. **PR size** (owner 4 Dec; generated files and fixtures not counted):
   - An own PR only at 100 product lines or more, for a tier-1 wall path, or to fix a red main or queue.
   - Smaller tier-2 work goes on `<lane>/bundle-N`, one commit plus its test per item; NEW at 150 lines, 3 items or
     4 h, whichever comes first.
   - At most about 400 lines; above that, stacked branches.
   - Trivial (under 30 lines; only tests, docs or config values; no wall path) lands on self-review and green CI.
   - Tier 2 gets one review round; a later fix merges on green CI with a test that fails without it.
6. **Posting**: edit `inbox/<key>.md` on `briefs/inbox`, newest on top, commit as the bot, push. Refused: fetch,
   put your post back on top, push again. A REV lane also posts each VERDICT in the builder's inbox, with
   `(from <key>)` as its first line.
7. **Never write**: a cross-repo kernel reference (`owner/repo#N`, a kernel pull or issue URL; write "kernel PR 126");
   a customer, employer or product name; an email outside `@example.test`; a local absolute path; a secret.
8. **Wakes**: you wake on a DM or the end of your own work.
   - With work, keep working in long turns.
   - While only waiting on a verdict, end your `/loop`. Mid-item (unpushed work), at most one safety heartbeat every
     180 min.
   - Never post a STATUS with nothing new. Trim tool output.
9. **Finishing**: with an empty list, post DONE listing every branch with its sha and state (landed, in review,
   handed to a lane), plus a clean `git status`, then end your loop. After the orchestrator's CLOSE, post CLOSED with
   the same list. The status board is transport issue 1.
