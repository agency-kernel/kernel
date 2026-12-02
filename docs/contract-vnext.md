# Contract vnext

- **Status:** written by `tools/contract/bump.py` on branch `kd5/partner` (back office lane KD5, D9), from main's
  newest version; the merge queue numbers it at landing (`tools/merge-queue/renumber.py`).
- **Frozen files:** `contracts/vnext/surface.txt`; `http.json` and `http-modules.json` are unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive: one entity and two reason codes; nothing removed or narrowed.

- The tutoring pack gains `partner` (D9) on the generic records edge: an organisation the agency works with, told
  apart by `kind` (partner, sport_club), with `name`, `code` (unique when set), `description`, `sport_id` (a
  `ref_item` of kind sport) and the read-model `sport_label`, an address (`address_line1`, `address_line2`,
  `postal_code`, `city`, `country`), the person to call (`contact_name`, `contact_email`, `contact_phone`), an https
  `website`, `notes`, and an active → archived lifecycle (`archive`, `reactivate`; archived is read-only).
- Reasons (422): `partner.sport_kind` (the sport is not an item of kind sport), `partner.website` (not https, or
  with a user part such as `https://a.example.test@b.example.test/`).
- Access: partners are staff-only. Managers, coordinators and remote coordinators read them; a tutor, a guardian
  and a learner get the answer of an unknown id (404, the same body) on every route that takes a partner's id
  (detail, change, commands on both routes, history), 200 with nothing in it on list, search, count and export, and
  403 on create (no create right anywhere). Only managers
  create, change and run their commands. The person to call (`contact_name`, `contact_email`, `contact_phone`) and
  `notes` are internal (ADR 004 field masks): managers and coordinators read them, a remote coordinator reads them as
  null in details, lists and exports and never sees them in the history; no list searches, sorts, filters or counts
  by them (`list.not_sortable`, `list.not_filterable`). The system timer reads no partner.

## Who must follow

- HTTP clients and the UI: show the two new reasons with their labels. Partner and club pages read
  `/v1/records/partner` filtered on `kind`; the sport picker reads `/v1/records/ref_item` filtered on `kind: sport`.
  Only staff are offered the partner pages (a tutor's, a guardian's or a learner's list is empty), and only a manager
  create, edit, archive and reactivate.
