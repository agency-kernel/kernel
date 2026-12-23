# Contract vnext

Frozen by the merge queue from v121 or later (it numbers it when the branch lands). Changed: `surface.txt`, `http.json`.

## What changed

- A blueprint may declare `form_rules` (ADR 033): when a field is shown, required or read-only. `manifest::form_rules`
  holds the declaration; `Blueprint` gains the list (empty by default). Config keys `forms.rules_max` and
  `forms.expression_max_length` limit it at load.
- Three reasons: `form.field_hidden` (422), `form.field_required` (422) and `form.field_read_only` (409), each with
  `field`. `/v1/records` answers them on a create, an update or a command of an entity that declares `form_rules`, in
  a preview as in the write.
- `/v1/meta/{entity}` gains `form` on each field (`{ visible, required, read_only, when_hidden }` for the caller's
  roles, null without a rule) and once for the entity (`{ relations, defaults, time_zone }`, null without rules).

## Who must follow

Nobody has to: every key is optional, and a pack without `form_rules` behaves as before.

A pack that adds `form_rules`: its forms may be refused with the new reasons, so its screens show refusals at the
field they name, as the records forms do.

A client with its own forms: read `form` to hide, ask and lock fields as the server will. One that ignores it keeps
working; the server's preview still answers every refusal.
