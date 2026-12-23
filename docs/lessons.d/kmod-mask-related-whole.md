# Findings: kmod/mask-related-whole (x-nightly-reds #79, step 1)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-mask-related-whole-1 | The mutation `field-mask-related-whole` survived every night: its test's guard named one field (`s.comment`), so the arm for a related record used whole (`None`) was never run, and emptying it changed nothing the test saw | A mutation of one arm of a match needs a test that takes that arm; when a mutation survives, first check which arm the test reaches before suspecting the code | `a_command_using_a_related_record_whole_is_refused_and_off`; mutation `field-mask-related-whole` | 004 | done |
