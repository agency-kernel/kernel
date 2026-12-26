# Findings: kmod/write-check (modules' write checks, for k-match-compatibility's pairs made by hand)

Rows to fold into `docs/lessons.md` when this branch lands.

| ID | Finding | Rule | Check |
|---|---|---|---|
| kmod-write-check-1 | A module's rule about a record (the compatibility of a pair) held only on the module's own route: the same record written on the records route, by a command, an import or a cascade skipped it | A module that must judge an entity's writes declares `provides.write_checks`; the kernel calls its check in its one create and its one update, every path included, and refuses the write when the module is on and no check is registered | `a_write_check_judges_every_write_path`, `a_missing_write_check_refuses_the_write`; mutations `write-check-on-create`, `write-check-on-change`, `write-check-registered` |
| kmod-write-check-2 | A check that reads outside the write's transaction does not see what the write did; a read under another user's context inside the writer's session would be judged as the writer | The check's reads run in the write's session, as the writer or a principal the pack declares (judged by its own role, as a cascade's `run_as`); any other context is refused | `a_write_check_reads_inside_the_write`; mutations `write-check-reads-in-the-write`, `write-check-reads-only-as-writer` |
