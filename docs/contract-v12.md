# Contract v12

Frozen by `tools/contract/bump.py` from [contract v11](contract-v11.md) (main's newest: sign-in tokens from the
identity provider), on branch `feat/occurrence-parent-child` (planning step 8). Changed: `surface.txt`,
`http-modules.json`. Additive only.

## What changed

- Manifest: `Blueprint.cascades` (`CascadeDecl`: a command run, fields copied or a re-derivation over a relation, in
  the triggering write's unit of work; planning step 8, ADR 018 amendment). Optional, empty by default.
- Manifest: `ConflictDecl.group` (optional): a reference to the same entity naming a record's group. A record never
  conflicts with its group, with the records of its group, or with the records whose group it is (a joint session
  and its children share their slot); everyone else still does. Checked at load.
- Reason codes: `cascade.refused` (409, `relation`, `command`): a cascade reached a related record the caller may
  not change; `occurrence.not_in_joint` (422): a child's parent is not a joint session, or a joint session has one.
  `occurrence.parent_not_planned` (422): a child may join only a joint session that is still planned.
- Surface: `crates/manifest/src/model/cascade.rs` (`CascadeDecl`) is part of the frozen surface.
- Module routes: occurrence rows carry `kind`, `parent_id`, `classroom_id` and `version`;
  `GET /v1/occurrences?nested=true` adds `children` to each row; `POST /v1/occurrences` takes optional `kind` and
  `parent_id` (`classroom_id` was added by v8's branch).

## Who must follow

Nobody must: existing packs load unchanged and existing clients ignore the new fields. Packs that want parent/child
records declare a relation and `cascades`, and a conflict `group` if a group shares its slot; clients that show
joint sessions read `children` from the nested list.
