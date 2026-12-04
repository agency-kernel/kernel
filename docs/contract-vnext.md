# Contract vnext

Frozen by the merge queue from v44 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Blueprint commands (G67): `requires_when`, a list of `{ when: { <field>: [values] }, fields: [...] }`. Besides
  `requires`, a command requires an entry's `fields` when the record's `when` fields each hold one of the listed
  values (`null`: no value). Refused like `requires`: one `command.field_required` (409) per empty field, in one
  answer, before the guards; a row's command flag is off while one is empty. Checked at load: a `when` field has
  declared options (not a multi-select), is not given or set by the command, and lists only its options (`null` only
  on a nullable field); each entry requires at least one field `requires` could name, none already required.
  `manifest::CommandDecl` gains `requires_when`, with the new type `manifest::RequiresWhen`.
- Report sections: `occurrence_mode` (the session's delivery mode, copied when the section opens, internal like the
  form; filterable). `hand_in` requires the remote form (ratings, subject, summary, activities) when the mode is
  remote or not copied, and the in-person form (a first subject, feeling, comment) when it is in person.

## Who must follow

Nobody: an existing blueprint without `requires_when` behaves as before. A pack that builds `CommandDecl` values in
code adds `requires_when: vec![]` (or `..Default` where it has one). Report pages that show the in-person form now
get `command.field_required` for `subject_1_id`, `feeling` and `comment` on an in-person session's hand-in.
