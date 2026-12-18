# Contract vnext

Frozen by the merge queue from v63 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Additive: five optional inputs on two module create routes; nothing removed or narrowed.

- `POST /v1/occurrences` and `POST /v1/series` take a session's teaching context (G-PCB-4): `programme_id` (a
  programme), `level_ids`, `subject_ids` and `specialty_ids` (lists of reference item ids, each of the field's own
  kind: level, subject, specialty) and `class_name` (text, at most 80 characters). All optional. Each id is checked
  against the writer's view of reference items and its kind: an id of another kind, another agency's or an unknown
  one is refused alike (`field.ref_not_found`, 404). A series stores its context and gives it to every occurrence it
  generates. Both route previews (`dry_run`) take them as the write does.
- The tutoring pack's `occurrence` and `series` gain the five fields; occurrence lists read `programme_label` and
  the list labels `level_labels`, `subject_labels`, `specialty_labels` (`[{id, label}]`, under the reader's view).

## Who must follow

- Nobody has to. A planning form may send the new inputs; a client that sends none gets what it got before.
