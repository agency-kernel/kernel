# Contract vnext

Frozen by the merge queue from v290 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- New command `hand_over` on `volunteer_assessment` (input `written_by`): a manager gives an unfinished text of the kinds
  staff write to another writer, who must be allowed to write that kind and not be who it is about. Its writer cannot
  (`volunteer_assessment.own`, 409), nor can it go to who writes it already (`volunteer_assessment.same_writer`, 409). New
  field `former_writers` (user ids, read only): nobody in it decides on the text.
- New record `daily_report` (generic routes `/v1/records/daily_report`): one per school (`site_id`) and local `day`, opened by
  itself, `to_complete` then `done`, with `remarks`, `completed_by` and `completed_at`. Nobody creates or edits one;
  commands `complete` and `correct` (input `remarks`), for coordinators of the school and managers. It lists no session:
  a screen reads the day's sessions of the school.
- Settings `daily_report.on` (off by default), `daily_report.at` (local time), `daily_report.days` and `daily_report.told`
  (which staff of the school get the in-app message `message.report.daily_available`).
- `StaffSet` (`recipients: [{ staff: ... }]`) may give `roles_key`, a `text_list` setting of roles read when the message is
  queued, in place of `roles`.

## Who must follow

Rust code that builds a `StaffSet` literal gives `roles_key: None`.
