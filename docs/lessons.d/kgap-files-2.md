# Findings: kgap/files-2

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file upload, step 2 part 2 of ADR 031).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-2-1 | A file has its own write path (bytes in their own table), so its access checks could have been written again beside the record update's (edit, update fields, masks, read-only states, locks) and drift from them; and its metadata sits in a column no caller may write | A port that changes a record field writes it through the record update path, as a kernel-set value the update checks like a written field (`s_update_as`): update fields, masks, read-only states, locks, edit and trail, one code path | kernel tests::files::a_file_field_is_written_only_by_a_port_through_the_record_update (plain update refused, no edit, another agency, a value outside the update fields, an internal file field and a writer with edit but not view_internal, read-only state); mutations kgap-files-port-values-are-update-fields, -port-values-are-masked, -file-column-is-kernel-set. A file field is never in a `self_update` list today, so the G6 self-update path takes no port value | 031 | enforced |
