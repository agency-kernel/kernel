# Findings: fix/oakridge-command-labels

Same columns as [lessons.md](../lessons.md). Follow-up to cmd-1 (fix/command-strings): the commands that had no label at all.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cmd-2 | 13 oakridge-tutoring commands (learner.*, report_section.*, report_score.update, occurrence.move and cancel) and 4 lumen-learning ones had no `command.<id>` string in core or tenant i18n, in either locale: wherever a page gave no label of its own, the renderer showed the raw id, "+" or a generic "Submit". Nothing failed, because a label was only checked when a page asked for one by key | Every command a page names has a label in core or tenant strings in every locale the tenant declares; core holds the pack's neutral wording, a tenant overrides only where it words the action its own way | `test/unit/command-strings.test.ts` "every command a page names has a label in core or tenant strings" (every tenant, locale, role, size and page), red on f8b18bf | 012 | enforced |
