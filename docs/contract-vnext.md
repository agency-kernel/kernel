# Contract vnext

Frozen by the merge queue from v268 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- HTTP: a participation carries `occurrence_mode` (filterable) and `occurrence_status`, its session's, read under the
  reader's own view of the session. Whoever gave a remote tutorial reads its attendance and no longer writes it
  (`participation.remote_attendance`, 409; `_can.edit` is off); other staff do. The reason `other`, the platform's or the
  agency's item with that code, needs a non-blank `attendance_note` (`participation.absence_note_required`, 422).
- Manifest: a record rule may have a `when`, on visible fields of the row: it asks nothing of the other rows, its
  `require` reads a blank text as no value, and a writer who may not see an internal field it reads is refused
  `field.hidden` on those rows alone.

## Who must follow

Clients that let a tutor record a remote tutorial's attendance, or send the reason `other` without a remark. Rows stored
before keep what they hold until their reason or remark is written. A blueprint without `when` loads and checks as before.
