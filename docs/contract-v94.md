# Contract v94

Frozen by the merge queue from v92 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A blueprint field may be `type: file` (ADR 031), with `file: { max_mb, types }`. `types` comes from a closed
  list (`pdf`, `png`, `jpeg`, `webp`, `csv`, `txt`). `max_mb` only lowers the platform limit: it is between 1
  and the declared max of the new config key `files.max_bytes` (64 MiB), whose default is 10 MiB.
- A file field must be nullable, takes no default, `ref` or rules, and is never a create field. Load refuses each
  of these, and refuses a `file:` declaration on any other type.
- The record's column holds the file's metadata as JSON. A record create or update naming the field is refused
  `field.kernel_owned`, even when the field is an update field.
- The kernel table `files` (migration `0050_files.sql`) will hold a file's bytes, one row per record and field,
  under RLS. Nothing writes it yet: the files port and its routes follow.
- The tutoring pack's partner gets `agreement`: a PDF up to 10 MB, internal, an update field (column `agreement`
  jsonb, in the same migration).
- New config key `files.max_bytes` (int, platform and tenant, a ceiling). Nothing reads its value yet; the files
  port does.
- New manifest types: `FileDecl`, `FileKind`, `Field.file`, `FieldType::File`.

## Who must follow

- Pack authors who add a file field.
- Code that matches every `FieldType` variant needs a `File` arm. In the kernel, a file is never a command input,
  a message payload value or a matching operand; CEL reads its metadata as a dynamic value.
