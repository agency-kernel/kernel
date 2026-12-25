# Findings: kconn/roles-flake

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-role-check-test-flake.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| roles-2 | A test slept 3 s, then let the database answer; a slow worker had not tried it yet, and a merge run went red | A test waits for the line or the port that says a process got there, with a limit; never for a fixed time | review; `api_and_worker_check_the_role_once_the_database_answers` waits for "not checked yet" | 027 | agreed |
