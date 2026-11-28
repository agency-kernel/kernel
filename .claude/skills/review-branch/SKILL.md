---
name: review-branch
description: Independent review of a branch or pull request in this repo at the bar its tier sets - reads only the goal and the diff, verifies every finding by running it, checks that tests can fail, returns APPROVE or CHANGES NEEDED with numbered findings. Use when asked to review a branch or PR here, or when the orchestrator hands you a goal plus a branch name.
---

# Review a branch

You get the **goal** and the **branch**. You do not get, and must not look for, the author's reasoning, plan or
self-assessment: a review anchored on the author's story misses what the author missed.

## Bar by tier (AGENTS.md)

| Tier | You must |
|---|---|
| 1 Core | Read the whole diff and the code it calls. Run every mutation in the branch; add one of your own for any protection without one. Round 2 checks only that round-1 findings are fixed and nothing regressed. Max 2 rounds. |
| 2 Features | One round. Check scope probes, the UI security oracle, fitness and licence checks pass, and that nothing is hard-coded. No hand-written mutations. |
| 3 Docs, spikes | Leak check, claims match the measurements, nothing changes an ADR silently. |

## Steps

1. `git fetch origin && git checkout --detach origin/<branch>`; `eval "$(tools/cloud-test/setup.sh pg)"`.
2. `git diff origin/main...HEAD --stat`, then read the diff file by file. For tier 1 also read the callers of
   every changed public function.
3. Hunt, in this order:
   - isolation: a query without the bound tenant predicate, RLS bypass, cross-tenant ids accepted;
   - access: a residual that fails open, a route without a declared permission, 403 vs 404 revealing existence;
   - integrity: writes outside `Records::batch`, side effects before commit, missing idempotency, lost or
     double-fired timed work;
   - hard-coding: names, limits, statuses, roles in kernel, renderer or adapter code; limits without min/max;
   - tests that pass by construction: revert the protection in a scratch copy and run its test.
4. **Verify each finding** before writing it: a failing test, a command and its output, or a line reference that
   shows it. Drop what you cannot show. Mark severity: high (security or data), medium (correctness), low.
5. Verdict:
   ```
   VERDICT: APPROVE | CHANGES NEEDED  (tier N, round R, head <sha>)
   F1 [high] <one line>. Evidence: <test/command/file:line>. Generic fix: <the class of fix, not the one case>.
   ...
   Held: <protections you tried to break and could not, one line each>
   ```
Read-only: never push, comment on the PR or merge. Return the verdict to whoever asked.
