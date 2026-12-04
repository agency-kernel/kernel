---
name: rebase-lane
description: Bring a lane branch onto the newest kernel main after main moved or the orchestrator says "rebase" or "does not merge cleanly" - one commit on the new main, conflicts resolved, checks rerun, and a delta the reviewer can check fast. Use for REBASE posts, merge-tree conflicts, and PRs parked for conflicting with main.
---

# Rebase a lane branch

Goal: the same reviewed change, as one commit on the newest `kernel/main`, so the reviewer checks only the delta.

1. **Fetch and look**:
   `git fetch kernel main && git merge-tree --write-tree kernel/main <branch>`. If it is clean and the brief asks only
   for a base check, report that and stop: a clean merge is not a reason to rewrite.
2. **Replay** the branch's own change on main:
   ```sh
   git switch -c <branch>-rb kernel/main
   git cherry-pick <first>^..<last>     # the branch's own commits, not main's merges
   ```
   Squash to one commit if the brief asks for one commit per push.
3. **Conflicts**:
   - Generated files (`schema.cedarschema`, `generated/*`, generated workflows): take main's version, then run
     `tools/regen.sh` (or the generator named at the top of the file).
   - Lessons, mutations and other add/add tables: keep both sides' rows.
   - Code: keep main's behaviour and put your change on top. If main already contains your change, take main's side
     and say so; a branch whose tree then equals main has nothing left to land.
4. **Check**: `KERNEL_MAIN_REF=kernel/main tools/lanes/check.sh` green, and the merge-tree against `kernel/main` clean.
5. **Prove the delta**. `git range-diff <old-base>..<old> kernel/main..HEAD` (or `git range-diff kernel/main <old>
   HEAD`; never the `A...B` form, which lists main's new commits as removed), or `git patch-id --stable` on both. It
   shows `=` (same patch), or names each hunk that changed and why.
6. **Push** to the same branch name when the push is accepted. If the proxy refuses a force push, push `<branch>-2`
   and say so. Never push over an approved sha without saying it in the post.
7. **Post** NEW with the new sha, the base, "rebase of the approved <old sha>", and the range-diff result:
   "same patch" or the hunks that changed. The reviewer then checks only those.
