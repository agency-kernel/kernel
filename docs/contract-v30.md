# Contract v30

- **Status:** frozen by `tools/contract/bump.py` from [contract v29](contract-v29.md), on branch
  `feat/individual-actor`. Numbers follow landing order; on a conflict in
  `contracts/`, run `tools/contract/bump.py --redo`.
- **Frozen files:** `contracts/v30/surface.txt`; `http.json` and `http-modules.json` are v29's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one reason code, one field and one relation read mode; nothing removed or narrowed.

- Reasons (422): `individual.actor_not_member`, no params: the user an individual links (`actor_id`) holds no
  membership the writer can see at the individual's site in the role that goes with its kind (tutor: tutor,
  learner: learner, guardian: parent, staff: referent, coordinator, remote coordinator or manager), or is an id nobody
  holds. A membership the writer cannot see neither refuses nor helps: hidden and unknown answer alike.
- Relations (`RelationDecl.read`): a new value `visible`. The relation reads only the rows the writer sees; a hidden
  row neither refuses the write nor counts. Only record rules with `on_set` may read it, and only as the range of a
  positive `exists`; while a blueprint has one, `related` is used only as `related.<name>` (checked at load, lesson
  ia-3).
- The tutoring pack's individual gains `actor_id` (nullable uuid: the user id pairs, sessions and memberships name),
  in the create and update field lists and in `list.filter` (`eq`, `in`, `not_in`, `is_empty`, `is_not_empty`). Not
  unique. Existing individuals read it as null until staff link them.

## Who must follow

- Person pickers (pairs, sessions, learner links): list individuals with the filter
  `{"field":"actor_id","op":"is_not_empty"}` and send the picked individual's `actor_id`, never its `id`.
- Directory screens may show and edit the link and should show `individual.actor_not_member` on the field. In
  practice managers link staff (and tutors) only, since they see no family memberships; the coordinators of the
  individual's site link learners and guardians too.
- Translations: `reason.individual.actor_not_member`, `field.individual.actor` (English given).
