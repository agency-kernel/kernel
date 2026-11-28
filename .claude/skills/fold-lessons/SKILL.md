---
name: fold-lessons
description: Fold per-branch lesson files (docs/lessons.d/*.md) of merged branches into docs/lessons.md and docs/guards.md with final numbers, keeping each rule's check and status. Use after one or more branches merge to main, when lessons.d has files of merged branches, or when asked to "fold the lessons".
---

# Fold lessons

Runs on main (or a `chore/fold-lessons-<date>` branch), never inside a feature branch.

1. List `docs/lessons.d/*.md`. Keep only files whose branch is merged: `git branch -r --merged origin/main`, or the
   branch is gone and its merge commit is on main.
2. For each row:
   - Same rule already in `docs/lessons.md` or `docs/guards.md`: merge into that row (add the check, upgrade the
     status), do not duplicate.
   - Otherwise append to the right section with the next free number. Rules about past platforms' problems go to
     guards.md; rules from our own reviews and surprises go to lessons.md.
   - Keep the status honest: `enforced` only if the named check exists on main. Check it with a grep for the test or
     mutation id.
3. Replace branch-prefixed ids (`msg-3`) in code comments, `tests/mutations.d/*.yaml` `rule:` fields and ADRs with the
   final id (`git grep -n '<old-id>'`).
4. Delete the folded `lessons.d` file. Leave files of unmerged branches alone.
5. Commit `Fold lessons from <branches>`; tier 3, leak check, merge.
