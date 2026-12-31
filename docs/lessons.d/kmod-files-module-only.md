# Findings: the files port on a module's update (kmod-files-module-only)

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-files-module-only-1 | The records edge and a bulk update refused a write on a table whose update is a module's, but the files port (PUT and DELETE /v1/files/...) did not: anyone with edit could write a file only the module writes, for example into a field an erase emptied | Every generic path refuses a write on a module's update (`record.module_only`), the files port included; the module writes the file in its own batch | `the_files_port_writes_nothing_where_a_module_alone_updates`; mutations `files-put-module-only-ignored`, `files-delete-module-only-ignored` | 031 | enforced |
