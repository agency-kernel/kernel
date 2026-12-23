# Findings: kgap/feedback-guardian-read

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row k-feedback-guardian-read (owner decision D21, 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-feedback-guardian-read-1 | A guardian read nothing of their child's session feedback (sf-1 kept it from every parent, and a mutation held that), while the owner wants families to see how the pupil rated a session | A guardian views the complete feedback of the children their parent memberships give them legal authority for (`Role::"parent".children.contains(resource.beneficiary) && resource.status == "complete"`), every answer; a draft, their child's included, and another pupil's feedback read like an unknown id; they write nothing: the permit is `view` only, a draft is not visible to them, and a complete row is locked for every writer (sf-3). sf-1 is rewritten and `feedback-no-guardian`, which asserted the opposite, is removed | `a_guardian_reads_only_their_childs_complete_feedback` (draft, other pupil, edit) and the parent rows of the existing read and write probes; mutations kgap-feedback-guardian-reads, -no-draft, -own-child | 004 | enforced |
