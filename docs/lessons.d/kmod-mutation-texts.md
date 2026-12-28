# Findings: kmod/mutation-texts

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Two mutation entries that reviewers found not doing their job (one survived, one failed for another reason).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| mt-1 | Mutation match-accept-recheck-dropped survived: once the module's write check judged every outcome create, the accept's own compatibility recheck judged the same pair with the same principal and refusal, so no test could fail without it. | One judgement per protection: when a second path covers a check completely, drop the first and make the second required at load, rather than keep a line no test can fail. | Load refuses a matcher with compatibility rules whose module has no write check on its outcome, or one on another entity only (`matcher_compatibility_refusals_at_load`); mutations `match-outcome-write-check-required` and `match-accept-judged-by-write-check` (the accept path, rev5 #212); the first also replaces `match-pair-by-hand-declared` (its edit is now a load error). Every lesson row citing a renamed id is updated (fitness S13). | 022 | enforced (tier 1) |
| mt-2 | Mutation self-update-by-user reported failed-otherwise: loosened, `by: site` is still refused by a later load check, so the case fails on its message assertion, not on loading. | A mutation's `fails_with` names the failure the loosened code really gives; rerun the entry after a nearby check changes. | Entry text updated; `scripts/mutate.sh --only self-update-by-user` caught. | — | fixed |
