# Findings: a file written in a batch (kmod-batch-write-file)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-batch-write-file-1 | A module could write a record and its other writes in one unit of work, but a file only on its own after it: a signed record could commit without its signed copy | Every write a module makes for one act goes in one batch, a file included; a file in a batch has every check of an upload and commits with the batch or not at all | `a_file_in_a_batch_commits_with_its_records_or_not_at_all`; mutations `batch-file-own-unit`, `batch-file-once-ignored`, `batch-file-size-unchecked`, `batch-file-tenant-total-unchecked` | 031 | enforced |
