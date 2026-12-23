# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- The `Files` port (kernel-api) puts a file: `put_file` at a `FileAt` (entity, record id, field), answering a
  `FileMeta` (name, type, size, sha256). It is an update of the field: the record's `edit`, the field among its
  update fields, not in a read-only state; a hidden record is not found. The type is read from the content:
  `file.type_refused` (422), `file.too_large` (413, `max`, over `files.max_bytes` or the field's `max_mb`),
  `field.not_a_file` (422). A put replaces the field's earlier bytes in the same transaction.

## Who must follow

- Modules that store a file call `Files::put_file`; nothing else writes a file field. No route changes yet.
