# Findings: kgread/guardian-site-label

Same columns as [lessons.md](../lessons.md). G41 re-opened from the walkthrough.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgread-guardian-site-1 | A summary field that is a label (`site_label`) read null for the guardian: the label is read under the reader's view of the unit, and no family grant saw a unit; the walkthrough also ran on a kernel from before the summary grant landed | A summary that names a label also grants its reader the labelled record, narrowed to their own (a parent's `units`); a re-opened gap is first reproduced on the demo seed at the newest main | `people.rs` `a_guardian_reads_their_family_s_site_by_name`; mutations `kgread-guardian-site-grant`, `kgread-guardian-site-own-only` | 004 | enforced |
