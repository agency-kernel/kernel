# Contract vnext

Frozen by the merge queue from v100 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- The `Files` port (kernel-api) puts a file: `put_file` at a `FileAt` (entity, record id, field), answering a
  `FileMeta` (name, type, size, sha256). It is an update of the field: the record's `edit`, the field among its
  update fields, not in a read-only state; a hidden record is not found. The type is read from the content:
  `file.type_refused` (422), `file.too_large` (413, `max`, over `files.max_bytes` or the field's `max_mb`),
  `field.not_a_file` (422). A put replaces the field's earlier bytes in the same transaction.
- `get_file` answers a `StoredFile` (its `FileMeta` and bytes) as a read of the field: the record's `view`, and
  `view_internal` for an internal field. `delete_file` is an update of the field to null, its bytes removed in the
  same transaction. A hidden record, a masked field or a field without a file is not found, for both.
- A port's file write's trail row carries `<field>_from` and `<field>_to` inputs, the digests before and after
  (`/v1/history` shows them as it shows any inputs: only to a reader with `view_internal`).

- New config key `files.tenant_max_bytes` (int, platform and tenant, a ceiling; default 1 GiB): a put past the
  tenant's stored total is refused `file.tenant_full` (409, `max`); a replace counts only the new file.

- New routes PUT, GET and DELETE `/v1/files/{entity}/{id}/{field}` (ADR 031): upload raw bytes with the name in
  `?name=` (body limit `files.max_bytes`, 413 `edge.body_too_large` past it), download as an attachment, delete.

## Who must follow

- Modules that store, read or remove a file call `Files`; nothing else writes a file field. No route changes yet.
