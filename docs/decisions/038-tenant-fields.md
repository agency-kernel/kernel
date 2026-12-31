# 038. Fields a tenant adds: definitions as data, values stored apart, private until given

- **Status:** proposed
- **Date:** 2026-12-22

## Context

An agency wants to keep something the pack does not know (a badge number, how a family heard of it) without waiting for
a release. Today a field is a blueprint declaration: a column, its rules, its place in the policies, all checked when
the pack loads. A tenant can rename and hide fields (ADR 030) and own lists of values (ADR 035), but add none.

The risks: a new field that everyone reads by default; a tenant's field that collides with one a later pack release
adds; a value lost when a field is removed; a definition that slows or breaks every list; and a second path for
validation, masking, filtering and export that forgets a wall the first one has.

## Decision

1. **A definition is a record.** Entity `tenant_field`, one row per field, written by the roles that write agency
   settings and kept in the trail like any record:

   | Field | Meaning | Changes later |
   |---|---|---|
   | `entity` | the entity it belongs to: one of those the pack opens (`tenant_fields: open` on the blueprint; the definitions' own says `definitions`) | never |
   | `code` | stable key, unique per entity, retired codes included; a letter first, then lowercase letters, digits and single `_`, never a word CEL keeps, so that a condition can name it | never |
   | `type` | `text`, `long_text`, `int`, `decimal`, `date`, `bool`, `choice`, `choices` | never |
   | `label`, `labels` | default label, and one per language | freely |
   | `rules` | `required`, `min`/`max`, `max_len`: the pack's own rule names, closed | checked on later writes only |
   | `list_id` | for `choice` and `choices`: the option list it takes values from (ADR 035) | never |
   | `read_by` | roles that read it, besides those who read internal fields | by the same writers |
   | `by_person` | the person the record is about answers it themself (point 5); off by default, on a person only | by the same writers |
   | `sort_order`, `status` | order in a form; `active` or `archived` | freely |

   No expression, no reference to a pack's records, no format of the tenant's own: each is a later decision.
2. **Values live in a table of their own**, `tenant_field_values (tenant_id, table_name, record_id, vals jsonb)`, one
   row per record that has any, under the same RLS as every tenant table. Never a column added at run time, and
   never a key inside a pack's `json` field. A pack release can add any column without meeting a tenant's code.
3. **One name on the wire and in configuration: `x.<code>`.** A record answers `"x": { "<code>": value }`; a write
   sends the same, and only the codes it changes. `x` is reserved: no blueprint field may take it (load check). Forms,
   lists, filters, saved views, exports and conditions name `x.<code>`, so nothing can mistake one for the other.
4. **Private to staff until someone is given access.** A new field is read as an **internal** field is (ADR 004): by
   those whose policy gives `view_internal` on that record, and nobody else. `read_by` adds a role, **on the rows that
   this role by itself lets its holder view**, never on every row they see: a tutor who is also a parent reads a
   `read_by: [tutor]` field on the records they reach as a tutor, not on their own child's, and a role held at one
   site opens nothing at another. It adds no record. An unreadable field is absent from the answer and from
   `/v1/meta`; to filter, sort, group or export by it is refused as for an unknown one, so nothing tells that it
   exists. Whether a field is offered (in `/v1/meta`, as an export's column) goes by role, not by row: a holder of a
   `read_by` role that may view some records of this kind is offered it, also while they view none. The agency named
   that role; no value follows from it. The same reader rule holds wherever a value leaves the kernel: a record's
   history shows the change of a tenant field only to who reads that field there, an outbox event names the changed
   codes and never a value, and a message template cannot use one. The record's own person reads it only through a
   role in `read_by`, or where it is theirs to answer (point 5).
   Widening `read_by`, or giving a field to the person, opens values already stored: the console says so, with how many
   records hold one (`GET /v1/usage/{entity}?field=x.<code>`, to who may edit such records and reads the field), before
   it saves, and the trail keeps the old and the new list.
5. **Written by who may edit the record and reads the field.** Both, on the row as it is stored: a person who cannot
   read a field cannot overwrite it blind. A person's own `self_update` is not such an edit: it covers the fields its
   blueprint lists, and a tenant field is not one, whatever `read_by` says, with one exception (owner, 30 Dec 2026).
   **A field the agency marks `by_person` is answered by the person themself.** The record's own person then reads and
   writes it, on their own record alone, acting as themself, wherever the policies let them change that record at all
   (`self_update`). Nobody else gains anything: not another person of the same role, not a guardian or anyone who acts
   for them, and staff keep what they had. Such a write may name fields that are the person's and no other. It is off
   until the agency turns it on, and turning it off takes both rights back; the values stay. The department of a person
   is no such field: it opens them beyond their site, so it stays with the staff (ADR 004). The value goes in the same unit of work
   as the record: same version check, same trail, same refusal list. An unknown, archived or hidden code gets one
   answer, `field.unknown`.
6. **`required` binds a person who can fill it, on the next write.** A create is refused without the field only when a
   person makes it (as ADR 033 decision 6) and that person can read the field on the record being created; an update
   is refused only when it sends the field empty. Every other create goes through and leaves the field without a value:
   one by a timer, an automation or an import, and one by a person who cannot read it, who is told nothing. An old
   record without a value stays valid until someone edits that field. A form rule of the agency that hides the field
   (ADR 033 decision 15) goes first: what a person is not shown is not asked of them.
7. **Removing archives.** `archive` takes the field out of forms, lists, `/v1/meta` and filters; the values stay, and
   `reactivate` brings both back. There is no delete. A data-subject erasure clears `vals` with the record. Before it
   archives, a console reads where the field is used (`/v1/usage`, k-value-usage); a saved view that names it
   degrades with a reason, as for a removed pack field.
8. **Limits are declared keys:** active fields per entity, bytes of `vals` per record, and how many tenant fields one
   filter or sort may name. A filter compiles to a bounded lookup on the values table by record, after the view residual
   and the pack's own conditions. A field filtered often enough to need an index is a sign that it belongs in the pack.
9. **Conditions** (ADR 033) read `record.x.<code>`, for a tenant's own form rules only: a pack cannot name a tenant's
   field. A choice compares the option's code.

## Alternatives considered

- **A column per field at run time**: DDL from a tenant's click, one schema per tenant in a shared table, and locks.
- **One `jsonb` column on every table**: no join, but the pack's columns and the tenant's share a row: every write
  path, projection and own-schema placement changes, and an internal value travels wherever the row does.
- **A row per value** (entity-attribute-value): the cleanest to index, but a list of fifty people with ten fields reads
  five hundred rows, and a record's values are written and versioned together anyway.
- **Visible to everyone who sees the record by default**: the first note about a family would reach the family.
- **Definitions in the settings document**: no trail per field, one version for all, and no option list reference.

## Consequences

- Each blueprint decides whether tenants may extend it; none does until its policies have a `view_internal` answer.
- An entity the pack opens costs one read of its definitions per request, and one of the values per page of records when
  the caller reads at least one field; any other entity costs nothing.
- A filter on a tenant field matches a row only where the caller reads the field on that row. A row where they do not
  matches nothing, `not_in` and `is_empty` included: an answer would tell a hidden value from none.
- `/v1/meta` depends on the tenant and the caller for such entities: it is already served per caller.
- Exports get the caller's readable fields, after the pack's columns, under their label.
- A page asks for them with `own_fields`: a form in a group after its own, a record page in a section, a list as its
  last columns, the first six unless it says. Which they are is the server's answer; a page names none of them.
- Not yet: a tenant field that references a record, computed fields, promotion of a tenant field to a pack field.

## How it is enforced or revisited

- Kernel tests with a mutation each: a new field unseen by every role without `view_internal`; a person with two
  roles, one of them in `read_by`, reads the field on that role's rows and not on the other's, in the answer, a
  filter and the history; another tenant's definition and values; a hidden code and an unknown one answered alike on
  write, filter and sort; a field given to the person read and written by them alone, on their own record, and never
  beside a field that is not theirs; a required field refused to a person who reads it, while a timer's create and a create by a
  person who cannot read it go through without a value and without a word of it; a `self_update` that sends a tenant
  field; a value kept through archive and reactivate.
- The write-path fitness check covers the values table: only the kernel's record writes touch it.
- Revisit when a tenant needs a reference or an index: both change decision 1 or 8, not the wire form.
