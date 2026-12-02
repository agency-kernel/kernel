# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kd5/site-profile` (back office lane KD5, D10), from
  main's newest version; the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one optional blueprint key, two entities, three reason codes; nothing removed or narrowed.

- Blueprints may declare `tree: { closure, parent }` (`TreeDecl`): the records are the nodes of a kernel closure.
  A node created through the record paths gets its closure rows in the same write (its self link and its parent's
  ancestors), before the create condition judges it; its parent is fixed once created for every writer (a change
  is `field.not_updatable`, 422). Checked at load: a known closure, one node blueprint per closure, a parent that is
  a uuid `ref` to the same entity, an access map, a closed `update.fields` without the parent, no command that sets
  it.
- The tutoring pack's `org_unit` is that closure's node table (`tree: { closure: org_closure, parent: parent_id }`),
  its `parent_id` a `ref: org_unit`, and it now takes creates on the generic records edge (`parent_id`, `kind`,
  `name`). A manager creates a unit under a unit their manager membership's `scope` covers, never a root and never
  elsewhere (403), and renames units inside it; nobody else creates or renames units, and nobody moves one.
- It gains `site_profile` (D10) on the same edge: one per org unit (`org_unit_id`, unique, fixed once created) with
  about thirty optional fields (category, code (unique when set), registry code, address, phone, email, an https
  website, the head of the site and how to reach them, opening hours, access, public transport, step-free access,
  parking, capacity, rooms, pupils, area, priority area, equipment, agreement dates, notes) and the read-model
  `org_unit_label`.
- It gains `site_contact` (D10): the people to call at a site (`org_unit_id` fixed once created, `name`,
  `job_title`, `email`, `phone`, `main`, `sort_order`, `notes`, read-model `org_unit_label`).
- Reasons (422): `org_unit.parent_required` (a new unit sits under a parent), `site_profile.website` (not https),
  `site_profile.agreement_dates` (the agreement ends before it is signed).
- Access: a profile and a site's contacts are read by whoever sees the unit (remote coordinators every unit,
  coordinators the units they manage); a manager reads, creates and changes them for the units their manager
  membership's `scope` covers (404 outside it), like unit create and rename.
- `site_profile.website` also refuses an address with a user part (`https://a.example.test@b.example.test/`) and one without
  `//` after `https:`.
- The manifest refuses a blueprint whose records are a closure's nodes (an access attribute on `id` with a closure)
  that declares no `tree` and leaves `create` open.

## Who must follow

- HTTP clients and the UI: show the three new reasons with their labels. A schools page reads
  `/v1/records/site_profile` and `/v1/records/site_contact` filtered on `org_unit_id`; "new site" posts to
  `/v1/records/org_unit` with a `parent_id`, then the profile. Only a manager is offered create and edit, for the units in
  their `scope`; a manager whose membership has no `scope` creates no unit and sees no site record.
- Packs that declare their own org-unit blueprint: add `tree` to keep the closure in step with created units, or
  keep `create` closed.
