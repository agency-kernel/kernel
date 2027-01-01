# 031. Files: bytes in Postgres under RLS, read through the owning record

- **Status:** proposed
- **Date:** 2026-12-22

## Context

A record cannot hold a file today. Media items are a URL or a pack asset, and nothing is uploaded (contract v39).
Packs need files on records: a volunteer's onboarding documents, a background check, a school's agreement. The
feature audit counts "PDF only, 10 MB, replace on re-upload" as covered by a files service that does not exist yet
(docs/feature-gaps.md row 20), and config-blind-spots.md plans `fields[].file{max_mb, types[]}`. A file holds personal
data as sensitive as its record, so who reads it is an access question (tier 1). An object store is a paid service:
none is used without the owner's yes.

## Decision

1. **A port, one adapter now.** `Files` is a capability port (ADR 010) in `kernel-api`: put, get, delete, by
   tenant, record and field. The first adapter stores the bytes in Postgres, in a kernel table `files` (tenant,
   entity, record id, field, size, sha-256, the sniffed type, a sanitized display name, created by and at, the
   bytes as `bytea`), under the same row-level security as every tenant table (ADR 003). No other store, no paid
   service. An object-store adapter can follow behind the same port when the owner says yes.
2. **A field type.** A blueprint field `type: file` holds one file of its record. It declares `file: { max_mb,
   types }`: `types` from a closed kernel list (`pdf`, `png`, `jpeg`, `webp`, `csv`, `txt`), never an active type
   (no SVG, HTML or script), and `max_mb` only lowers the config limit. The record reads the file's metadata (name,
   type, size, digest), never its bytes. The field is nullable (a record exists before its file), takes no default,
   reference or value rules, and is never a create field; a record create or update naming it is refused
   (`field.kernel_owned`): only the files port writes it.
3. **Declared limits** (ADR 024): `files.max_bytes` (one file) and `files.tenant_max_bytes` (a tenant's total), each
   with a min and a max, platform and tenant scope, a tenant value lowering the platform one. The tenant total is
   checked under a per-tenant lock (as the settings version row is), so two uploads at once cannot both pass it; a
   concurrency test proves it. The upload route takes
   its body limit from `files.max_bytes`, not from `edge.body_max_bytes` (which stays for JSON bodies); a declared
   length over it is refused before the body is read (ADR 026's rule).
4. **Type by content.** The kernel sniffs the type from the bytes (magic numbers; text as valid UTF-8 with no NUL).
   The client's `Content-Type` and file name are never trusted: a file whose content is not one of the field's
   `types` is refused (`file.type_refused`), the name is kept as display text only (path parts and control
   characters stripped, length capped). `csv` and `txt` are both UTF-8 text and cannot be told apart by content: a
   text file takes the field's declared text type. A CSV is offered as an attachment only, never opened or parsed
   by the platform: a spreadsheet that opens it may run a cell starting with `=`, `+`, `-` or `@` as a formula
   (the reader's risk, as for any downloaded CSV).
5. **Read follows the record.** Upload, replace and delete are an update of the field: the caller needs `edit` on
   the record and the field in its update fields. Download is a read of the field: `view` on the record, and
   `view_internal` when the field is internal. A hidden, unknown or forbidden record or file gives the same answer
   (404). There is no public or signed URL: every download is an authenticated request, answered with
   `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff` and a sandboxing `Content-Security-Policy`.
   The route is `/v1/files/{entity}/{id}/{field}`: PUT takes the raw bytes (the name in `?name=`), GET answers them,
   DELETE empties the field.
6. **Lifecycle with the record.** A file belongs to one record and field. A record is created first, then its file
   uploaded, so there is no orphan to collect. Replacing a file deletes the old bytes in the same unit of work; a
   record deleted (an erasure), or a tenant removed, deletes its files with it. An archived record keeps its file
   under the same view rules as its other fields: archiving is a state of the record, not a deletion. Each upload, replace and delete writes a trail row
   (who, when, digest; never the bytes).
7. **Kept no longer than needed** (k-background-check). A command may empty a file field (`clears_files`): the metadata
   and the bytes go in its unit of work, after its checks. A field may name a timestamp the kernel stamps at each upload
   and empties with the file (`file.stamp`), so an automation deletes it after a time. That time may be a setting
   (f-files, 29 Dec 2026): a `relative_time` offset `after` a key counts in the key's unit, minutes or calendar days,
   and the key is a `ceiling`: its `max` is the longest the pack keeps the file, and an agency's value, or one stored
   earlier, is read no longer than the platform's (`background_check.document_keep_days`, 1 to 7). A change replans
   the files already waiting; a job planned under an automation's earlier version keeps that version's fixed delay. The trail keeps the digests of
   what was uploaded, never its name or its bytes; backups keep the bytes until they expire.
8. **Written once** (27 Dec, f-onboarding-docs-contract). A field may be declared `file.once` (a signed copy): it
   takes its first upload and no other. A second upload by anyone who may edit the record, and every delete, are
   refused `file.written_once` (409); the delete is refused from the declaration alone, before the record is read.
   The upload checks for bytes only after its record update, so a caller who may not see or edit the record gets
   its 404 or 403 whether a file is there or not. Of two first uploads at once, the update's version check sends
   the second back (409); a later one finds the first's bytes. A command naming the field in `clears_files` is refused at load. Only erasing the person
   (ADR 048) or removing the tenant takes it away.
7. **An agency's logos** (amendment, 26 Dec). Its logos and tab icon belong to no record: they are kept in the same
   table under an owner no entity can be named (`brand.pictures`), within the same tenant total, uploaded by whoever
   may set the setting `brand.pictures` (`PUT /v1/config/theme/pictures`, at most `brand.picture_max_bytes`; PNG,
   JPEG or WebP by content, never SVG). The setting names them by digest, so publishing, not uploading, shows them,
   and an upload writes no trail row: the settings history says who published which. This is the one exception to
   decision 5's "no public URL": a **published** logo is shown before sign-in, so anyone reads it with the app's own
   files; any other picture is read by those who see the settings. A picture that nothing names (no published value,
   draft or version) is deleted `brand.unused_picture_days` after it was last uploaded, at the next upload.
9. **A file in a unit of work** (29 Dec, kmod-batch-write-file). A module writes a file in a batch
   (`Write::File { at, name, bytes }` in `Records::batch`), so a record, the writes that go with it and its file
   commit together or not at all: a signed copy is never missing from the signature it copies. The write takes every
   check of a put (decisions 2 to 5 and 8: size, type by content, the tenant's total, the record's `edit` through
   its update path, a field written once), with the settings read in the batch's own transaction. A record the
   batch creates before it is named by the id its create gives it. It answers the file's metadata.
10. **A module's update, a module's file** (30 Dec, kmod-files-module-only). On a table whose update is a module's
   (`update.module_only`), the files port (put and delete) writes nothing and answers `record.module_only`, as the
   records edge and a bulk update already do: the module writes the file in its batch (decision 9). Refused from the
   declaration alone, before any read. Test `the_files_port_writes_nothing_where_a_module_alone_updates`, mutations in
   `tests/mutations.d/kmod-files-module-only.yaml`.

Added for media items (k-background-upload):

- A background takes an uploaded picture (`media_item.picture`: png, jpeg or webp) in place of an address, never both.
  Its readers are the item's: every member of the agency, signed in. It has no public address, like any other file.

## Alternatives considered

- An object store (S3-compatible) with signed URLs: cheaper storage at volume, but a paid service, a second place
  to secure and back up, and a signed URL is readable by whoever holds it, outside the record's access.
- Large objects (`lo_*`): outside the row, so RLS does not cover them and they need their own cleanup.
- A URL field only (as media items were at first): a person cannot attach their own document.

## Consequences

- The database grows with the files; `files.tenant_max_bytes` bounds a tenant, and backups carry the files with
  their records (one restore point).
- Bytes in `bytea` are read whole into memory: the size limit has a declared max well under the server's memory.
  The edge reads an upload's body (up to `files.max_bytes`) before the kernel checks the caller may edit the record:
  any signed-in member can make the server buffer that much once per request, within the edge's rate limits. A
  check of the record's `edit` at the edge, before the read, would cut that to the record's editors.
- No virus scanning yet: the type checks bound what can be uploaded, and a scanning step is a later port extension.
- Offline sync (ADR 016) carries the metadata, not the bytes.
- The native client asks no storage or photo permission: it picks a file with the system picker (expo-document-picker)
  and hands a download to the share sheet (expo-sharing). Both pass through the app's cache (expo-file-system), and
  each copy is deleted once read or shared.
- A screen that draws a file as an image (a person's picture, `detail@1`'s `picture`, k-person-picture) reads its
  bytes with the caller's token like any file call and draws them as a `data:` URL: the app's page policy allows
  images from itself and `data:` only (`img-src 'self' data:`, crates/server `ui::CSP`), never another origin.

**Added 30 Dec 2026 (row k-record-ocr): a form may fill in the date a PDF gives.** A file field names the date it can
give and the words it stands after (`file.reads: { into, after }`). `POST /v1/file-dates/{entity}/{field}` takes the
bytes and answers the date, before the record exists, to someone who may make such a record. An agency turns it on
(`files.read_documents`, off at first).
- It never decides: the person sees the date, may change it, and the record's rules judge what they send.
- Neither the bytes nor the date are kept or logged, and nothing leaves the server. No other data of the document is read
  out: its number is not.
- A PDF is untrusted: a 2 MB file can unpack to gigabytes and end the process that reads it. So the platform's own binary
  is started for each one as a reader, without environment (no database URL), with at most 256 MB, 4 s of processor and
  no file written, one at once. Whatever goes wrong there, the answer holds no date.
- It runs as the server's user: an empty environment does not stop code that took it over from reading the server's.
- After a word the first date is taken ("valid until" may follow), never a birth date. None is taken when two dates
  stand side by side (nothing says which cell of a table is which), when a birth was announced before the word and its
  date has not come, when it is older than the birth, or when two words give two different dates.
- A photo or a scan holds no text, so it is not read: reading images would bring an engine of its own into the image, for
  the owner to decide.

## How it is enforced or revisited

The port and route PRs bring a server test per rule: a file of a refused type or size, another tenant, a reader
without `view`, an internal field without `view_internal`, a replaced file's old bytes gone, a deleted record's file
gone, and a mutation for each refusal; and a fitness check that keeps the bytes out of list, export and history
answers. Revisit when a pack needs files over the declared max or the owner approves an object store.
