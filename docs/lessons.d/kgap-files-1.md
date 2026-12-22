# Findings: kgap/files-1

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file upload, step 2 part 1 of ADR 031).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-1-1 | A file is a field whose value is written by one port only (ADR 031), but a record field is written by any create or update listing it: a file field listed as an update field (that is how a role is allowed to upload) would also let a plain record update set the file's metadata, around the type sniffing, size limits and trail | A field written by one port only is a kernel-owned column for record writes, whatever the blueprint's update list says (the list then says who may use the port); it is never a create field, and its declaration is checked at load | kernel catalogue::a_file_field_is_never_written_by_a_record_write (create and update refused `field.kernel_owned`); manifest a_file_field_declares_its_types_and_size_and_holds_nothing_before_its_upload; mutations kgap-files-*; `file.max_mb` bounded by the declared max of `files.max_bytes`, not a literal (H11) | 031 | enforced |
