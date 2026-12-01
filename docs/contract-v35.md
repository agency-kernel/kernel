# Contract v35

- **Status:** frozen by `tools/contract/bump.py` from [contract v34](contract-v34.md), on branch
  `feat/self-profile` (G6). Numbers follow landing order; on a conflict in `contracts/`, run
  `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v35/surface.txt`; `http.json` and `http-modules.json` are v34's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: two reason codes, one blueprint key, a kernel action and the self profile; nothing removed or narrowed
except that a linked person's kind no longer changes and a person reference no longer names a principal.

- Reason (409, no params): `individual.kind_locked_while_linked`: an update changes the kind of an individual linked to
  a user (`actor_id` set). Unlink, change the kind, then link again.
- Reason (422, `field`): `field.reserved_actor`: a person reference (a field mapped to a `User` access attribute,
  such as a membership's or an individual's `actor_id`) names the system principal or an automation principal.
- Blueprints: `access.self_view { by, fields }` (manifest `SelfView`): `by` an access attribute of type `User`, the
  fields internal ones that no list filters, sorts or searches (checked at load). Those fields show to the reader
  who may `view` the row and is the person `by` names, besides the readers with `view_internal`.
- Kernel action `view_self` (fifth, with `view`, `edit`, `create`, `view_internal`): may read a record's `self_view`
  fields as its person; packs grant it in their self policies only. Cedar schemas declare it; `Role` gains
  `units: Set<OrgUnit>` (the org units of the caller's memberships in that role), read as
  `Role::"x".units.contains(resource.<attr>)` under that role's head.
- The tutoring pack: a person linked to an individual (`actor_id`) views it, read only, while they hold the membership
  its kind goes with at its site exactly and it is neither archived nor suspended; they read their contact fields, birth
  date and gender, never the notes or the exit reason. Any other individual reads as not found.

## Who must follow

- A "my profile" page: `GET /v1/records/individual` as the person lists their own individuals (one per kind and site
  they are linked at); show the contact fields read only.
- People pages: show `individual.kind_locked_while_linked` on the kind field; offer unlink before a kind change.
- Translations: `reason.individual.kind_locked_while_linked`, `reason.field.reserved_actor` (English given).
