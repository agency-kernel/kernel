# Findings: kmod/file-once

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. A file field written once (part 1 of f-onboarding-docs-contract).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-file-once-1 | A signed copy must stay as it was signed, but a file field took any later upload in place of the first and any editor could delete it: the record's `edit` was the only gate. | A field declared `file.once` takes its first upload and no other: a second put by an editor and every delete are refused `file.written_once` (409); the put checks for bytes only after its record update, so a caller who may not see or edit the record gets its 404 or 403 whether a file is there or not (a refusal that hangs on stored state comes after access); of two first puts the update's version check sends the second back, and a command naming it in `clears_files` is refused at load. Only erasure (ADR 048) removes it. | `crates/server/tests/files.rs` `a_file_written_once_is_never_replaced_or_deleted` (second put, delete, the first bytes kept, the same 404/403 to callers without access with or without a file, two puts at once); `a_file_stamp_and_what_a_command_clears_are_checked_at_load`; mutations `kmod-file-once.yaml` | 031 | enforced |
