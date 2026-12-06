# Contract vnext

Frozen by the merge queue from v53 or later (it numbers it when the branch lands). Changed: `surface.txt`
(branch kd3/create-copy-from-ref, lane KD3: G30). `http.json` and `http-modules.json` unchanged.

## What changed

Additive: one optional key on a blueprint's create block, and a create of the tutoring pack's session feedback that
needs less; nothing removed or narrowed.

- Blueprints (`UpdateDecl.copy`, create only): `create.copy: { field: relation.field }` names fields the kernel copies
  from a record's parent when the create leaves them out. The relation is a single `read: kernel` link through a
  `ref` (a fixed parent); the copied field has the parent field's type and nullability and is neither internal on
  the parent nor kernel-owned here (checked at load; refused on `update`). The copy is made after the `ref` check,
  so only a creator who sees the parent gets it. A value the writer sends is kept and still held to the parent by
  the blueprint's record rules. A copied field is not reported missing; its `ref` is.
- Tutoring pack: a session feedback copies its session's `site_id`, `provider_id` and `beneficiary_id`. A create may
  send `occurrence_id` and the answers only; copies sent that differ from the session are still refused with
  `session_feedback.occurrence_mismatch`.

## Who must follow

- The beneficiary's phone journey: start a feedback from a session's detail with `occurrence_id` only (and the
  answers); the site, provider and beneficiary come from the session.
- Clients that already send the copies: unchanged.
