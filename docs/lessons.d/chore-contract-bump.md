# Findings: chore/contract-bump

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bump-1 | On 27-28 Nov #39 and #49 both froze v2, then #42, #33 and the pilot all wanted v3; each landing meant renumbering rows and files by hand | A contract bump is `tools/contract/bump.py` (main's newest + 1, unchanged files copied, row and document written); a conflict in `contracts/` is resolved with `--redo`, never with a hand-picked number, and `--redo` keeps the branch's contract notes under the new number | `tools/contract/selftest.py` in ci.yml `check`: its digest matches every frozen row, and a planted bless becomes version n+1 with all files, the right digest and a document naming only the changed file | 028 | enforced |
