# Findings: proc2/short-skills

Rows to fold into [lessons.md](../lessons.md) at merge, same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| proc2-sk-1 | Every lane brief began with the same ~40-line common header (setup, identity, inbox, push rules), pasted by hand: each copy cost tokens in every session, copies drifted (the heartbeat rule changed twice on 3-4 Dec), and the recurring orchestrator moves (queue triage, rebase, handover) were re-explained in posts each time | A procedure repeated across briefs or posts is a skill in `.claude/skills/<name>/SKILL.md`, about one page, listed in CLAUDE.md; a brief names the skill instead of pasting it (`lane-wake` replaces the header) | `tools/ci/selftest.py` "skills": frontmatter name = folder and a description, at most 60 lines, a CLAUDE.md row, the four process skills exist; planted wrong name, long and unlisted skills are refused. Mutations `ci-skills-listed`, `ci-skills-one-page` | 028 | enforced |
