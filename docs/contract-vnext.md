# Contract vnext

Frozen by the merge queue from v320 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `Write` gains `Person { entity, fields, actor, unit }` (k-tutor-creates-pupil part 2): a person the caller brings
  in. The record is created as the caller with no person at `unit`; then the kernel mints the person's id, gives it the
  one role the record's kind carries at that unit and makes it the record's person. `actor` is the batch's name for the
  person: later writes holding it get the minted id. Refused: acting for someone or at a unit where the caller holds no
  role (403), a caller-set person (`field.not_creatable`), and new reasons `identity.not_a_person`,
  `identity.person_role`, `identity.person_unit` (422) and `identity.same_person` (409).
- `AccessDecl` gains `same_person` (`Vec<String>`, default empty): text fields that a person brought in must not share
  with a record of the same kind the caller reads, by its view or its summary (trimmed, without case).
- New route `POST /v1/occurrences/{id}/pupils` `{ entity, fields, role }`: the session's own provider, in person, a
  seated role. The answer is `{ record, dry_run }` (the new seat); `?dry_run` previews it.

## Who must follow

- Modules that match on `Write` exhaustively add the `Person` arm.
- Clients: show the new `identity.*` reasons like other refusals.
