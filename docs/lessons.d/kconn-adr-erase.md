# Findings: kconn/adr-erase

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-account-delete.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| erase-1 | The first draft of the erase let only fields that look personal be declared, but no type says "personal": a yes or no can be health data, and would have loaded in silence | An erase is declared for every field, gone or kept, and a field nobody decided about does not load | Loader test of part 1 | 048 | design-only |
| erase-2 | The first draft emptied the person's own rows and missed copies: a stored label on others' records, the replay kept under a staff member, a sign-up with no actor, the CRM that saw someone still active | An erase is proven by searching the whole database for a planted word, not by a list of places | The search test of part 3 | 048 | design-only |
| erase-3 | The ADR said the audit log holds no person of an agency, from its purpose; the row of a new agency holds its first administrator's email. The list of kernel tables was filtered by kind of column and missed three | A claim that a place holds nobody is read from what is written there; a list of tables covers all of them, "nobody" included | The table list and the search test of part 3 | 048 | design-only |
