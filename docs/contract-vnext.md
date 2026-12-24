# Contract vnext

Frozen by the merge queue from v130 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `MessagingFile` (messaging.yaml) gains `recipient_time_zone: Option<RecipientLocale>` (k-reader-time-zone): the
  record field holding a Party's own IANA time zone, declared like `recipient_locale` (a declared entity, a uuid party
  field, a text field) and checked the same way at load.
- A message's `timestamp` params (sent and in the inbox) now also give the reader's own wall time where it differs
  from the agency's at that instant: `2026-12-01 17:00 (Europe/Paris), 11:00 (America/New_York)`, with the reader's date
  when the day differs. A wall time of the fall-back hour names its offset: `2027-10-31 02:30 +01:00 (Europe/Paris)`.

## Who must follow

- Packs: optional. Without `recipient_time_zone`, messages read the agency's time only, as before.
- Templates and channels: nothing to change. A `timestamp` param was already text, written by the kernel.
