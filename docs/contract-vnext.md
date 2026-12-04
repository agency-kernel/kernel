# Contract vnext

Frozen by the merge queue from v44 or later (it numbers it when the branch lands). Changed: `surface.txt`
(branch kd3/provider-reads-beneficiary, lane KD3: G3). `http.json` and `http-modules.json` unchanged.

## What changed

Additive: one optional key on a blueprint's access block, one more role attribute in the Cedar schema, and new
reads for tutors in the tutoring pack; nothing removed from the surface. One narrowing in the pack: three learner
fields become internal.

- Blueprints (`AccessDecl.pairs`, `PairsDecl`): `access.pairs: { role, by, to, states }` declares a blueprint's
  live pairs: two `User` access attributes and live lifecycle states (checked at load). For a caller holding `role`,
  the kernel reads per request, inside the tenant, the rows where the caller is `by` in a live state, and gives
  their `to` people to the policies as `Role::"<role>".paired` (a new `Set<User>` on `Role` in the generated
  schema), readable only under that role's own head, like `children`.
- Tutoring pack: engagements declare their active pairs for tutors; a tutor views (never `view_internal`, never
  edits) the learner record whose `person_id` is one of them (`policies.d/provider-beneficiary.cedar`). A paused or
  ended pair gives nothing from the next request on.
- Tutoring pack, narrowing: a learner's `email`, `birth_date` and `notes` are internal. Managers and coordinators
  keep reading them (`view_internal` where they view the learner); anyone else reads them as null. They were read
  only by managers and coordinators before, so no reader loses anything.

## Who must follow

- The tutor's phone journey: a tutor's learner list holds exactly the beneficiaries of their active pairs (name,
  level, mode, group, site; contacts, birth date and notes null); join a pair or a session to its learner by
  `beneficiary_id` = the learner's `person_id`.
- Packs writing their own policies: `Role::"x".paired` exists only for a role a blueprint declares pairs for; the
  shape checks treat it like `children`.
- Back-office learner pages: unchanged for staff; a search by email still works for them.
