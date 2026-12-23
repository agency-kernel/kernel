# Findings: kgap/files-3

Same columns as [lessons.md](../lessons.md). Lane K-GAP, row 3 (file upload, step 2 part 3 of ADR 031).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-files-3-1 | An upload carries the client's name and declared type, both chosen by the client: trusting either lets a script or an SVG through as a PDF, and a name with path parts or control characters reaches every screen and download that shows it | A file's type is read from its bytes against the field's closed list, never from its name or declared type; text is the field's text type, never HTML; the name is display text only (last path part, no control characters, capped like a label). The bytes row is written only after the field's update passed, in the same unit of work, replacing the old one | kernel files::sniff unit tests; tests::files::a_file_is_put_through_its_records_access (type, the lower of the platform's and the field's size limit, no edit, another agency, replace, read-only); mutations kgap-files-put-is-an-update, -type-by-content, -size-limit, -field-limit-lowers, -replace-removes-old-bytes | 031 | enforced |
