# Findings: handing a staff text to another writer (k-assessment-kinds, second part)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-hand-1 | Only its writer writes a text and one exists per person, kind and year: when the writer leaves, an unfinished one keeps its place and nobody can go on | What a named person alone may do has a way on without them: a manager who is not its writer hands an unfinished one over, the rules on the writer are judged as on a create. The row keeps every former writer, and none of them decides on it: else a manager validates their own words once a colleague holds the pen | `a_manager_hands_an_unfinished_text_over`, `who_wrote_before_decides_nothing`; mutations `kmsg-hand-state`, `-own`, `-moment`, `-role`, `-person`, `-colleague`, `-same`, `-given`, `-approve`, `-send-back`, `-discard`, `-reinstate`, `-kept` | 004 | enforced |
