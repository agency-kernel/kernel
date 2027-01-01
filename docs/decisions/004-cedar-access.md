# 004. Cedar policy language for permissions; roles as tenant data

- **Status:** accepted, confirmed by spike S2 (26 Nov 2026)
- **Date:** 2026-11-26

## Context

Roles, scopes and field visibility must be configurable per agency, testable, and explainable. Hand-written checks drift.

## Decision

Code defines the action vocabulary. Agencies define roles from structured inputs in Studio; these compile to Cedar policies validated against a schema. One decision drives route checks, list filters, field visibility and navigation. List filtering uses Cedar's typed partial evaluation (`cedar-policy =4.15.0`, `tpe` feature): residual policies are translated to SQL, permits OR-ed and forbids subtracted, hierarchy answered by closure tables. Roles whose residuals contain shapes the translator does not know are rejected when published. RLS always applies as the second wall.

**Added 26 Nov 2026 (feature audit):**
- Every command carries **actor** and **subject**; policies see both. Commands can be declared `subject_only`
  (signature, sworn statement, consent, own decision): staff acting on behalf can fill steps, never these.
- Two more principal types: a **profile session** (a related Party, such as a child on a shared device, opened from
  a signed-in account with a server-checked PIN, attempt limits and lockout) and a **guest** (short-lived, signed,
  scoped to one record, such as a video room).
- Same-tenant scope tests are generated from the schema (ADR 023): about a third of the audited product's known
  bugs were same-tenant scope bugs (a parent listing other families' sessions).

**Added 29 Nov 2026 (role-scoped principal):** a scope belongs to its role. The principal carries, per role it holds,
the union of the scopes of its memberships *with that role* only, as the role entity's `scope` attribute (built per
request for the caller, so `Role::"coordinator".scope` is the caller's scope as a coordinator); there is no
all-roles union on the user. A policy that pairs a role with a scope reads that role's own scope
(`principal in Role::"coordinator"` with `resource.site in Role::"coordinator".scope`), so a coordinator of one site
who also holds a wider membership of another role is a coordinator of that site only. Reading a role the caller
does not hold has no value: on the list path (typed partial evaluation) that role's scope is unknown and the residual
is refused as untranslatable; only a concrete decision (the settings check) errors, and an error denies.

**Added 29 Nov 2026 (role-scope follow-ups):**
- A role's attributes are read only under that role's own head. A role literal may appear in a policy body only as
  `principal in Role::"x"` (or a set of them) or as the left side of `.scope`, `.children` or `has` when the head is
  `principal in Role::"x"`; in any other position (another role's attribute, a literal inside a record, a set or an
  `if` and read from there, a comparison) the set is refused when it is loaded or published
  (`access::roles::check_role_attrs`, on the parsed policies). Probes alone
  could not refuse it: a guarded read (`|| (principal in Role::"tutor" && resource.site in Role::"tutor".scope)`)
  leaves nothing unknown for a caller holding one role.
- Children belong to their role like the scope: `Role::"parent".children` is the union of the caller's parent
  memberships' `children` only; a staff membership listing children makes nobody a parent of them. System-role rows
  give neither scope nor children. There is no `principal.children`.
- Live pairs (added 3 Dec 2026, G3): `Role::"x".paired` holds the beneficiaries of the caller's live pairs
  in role `x`, read per request, inside the caller's tenant, from the rows of a blueprint that declares
  `access.pairs: { role: x, by, to, states }` (two `User` attributes, live lifecycle states) where the
  caller is `by` and the state is live. It is read like `children`: only under its own role's head, and
  `Role::"x".paired.contains(resource.a)` binds a record to the caller (`bound_leaf`). Ending or pausing the
  pair takes it away on the next request; nothing is stored on the membership.
- People on a record (added 23 Dec 2026): a blueprint may declare an access attribute `through: { entity, on, to }`,
  the people another entity's rows put on the record (a session's participants). Its Cedar type is `People`, whose
  members are users, and a policy asks `resource.participants in principal`: one of them is the caller. It is a
  sub-select on that entity's table, in the caller's tenant, both in lists and on one record, so taking the row away
  takes the access away on the next request. `ignore_states` names the states of that entity in which a row no longer
  counts (someone taken off a session keeps their row). A record may have several such attributes (who takes part, who
  booked), each with its own link. It binds a record to the caller (`bound_leaf`) and is no org-unit
  hierarchy: a writer's reach does not read it.
- Acting for someone (`check_acting_for`) stays role-independent by design: the subject must be listed as a child on
  any of the caller's non-system memberships, or hold a delegation to the caller. It decides only *whether* the
  caller may act for the subject; *what* they may then do is still the policies' answer for the caller's own
  principal, so it lends no role anything.
- A role whose own policies are not limited to a unit (`access::roles::unit_unlimited_roles`, derived from the live
  policy set: a permit on an org-located entity type whose condition does not tie a resource attribute to the
  caller, through the role's scope or children or equality with the principal; conservative, unknown shapes count
  as unbounded; a permit only for records lacking the one attribute that places each located type it matches in a
  unit, `!(resource has site)`, reaches no unit and is bounded; a type placed by several attributes gets no such
  bound, 28 Dec 2026, k-programme-window-site) is handed out tenant-wide
  only (kernel `reach`): the one granter membership must manage every org unit, or hold a role that is itself not
  limited to a unit. Such a permit charges the role its head binds; with no role in its head, the roles its body
  requires (`principal in Role::"x"`), or every ranked role when it tests roles any other way (negated, in `unless`
  or an `if` condition, `principal in` data). A body testing no role at all is a baseline every member holds,
  granter included, so it charges no role, but only while members hold it alike: if a forbid that tests a role can
  apply to the same entity type (`is` that type, `All`, or an unrecognised shape), or the body reads the caller
  beyond `principal.tenant` and `context.now`, it charges every ranked role. The baseline rule rests on the user
  entity having only `tenant` and the context only `now`; a new principal or context attribute is charged until
  this rule is revisited. In the tutoring pack that is the manager and the remote coordinator, so
  a site coordinator cannot make a remote coordinator although it ranks below them.

**Added 29 Dec 2026 (the grant table):** a right that needs no condition of its own is a row, not Cedar text:
`access/grants.d/<area>.yaml` of a pack, `{ id, roles, records, actions, reach }`, `actions` among `view`, `edit` and
`create`, `reach` `unit` (the units the role manages) or `all` (the agency). A row is compiled at load to one permit per
role and joined to the pack's policies, so every check on those holds for it, and the tenant is in each. The kernel's
own actions, any other condition and every forbid stay Cedar. A row says who may act; what a command also asks
(`access.doers`, guards, four-eyes) and what a reader may not see hold as before. The rows are what an agency will
switch off or add to, within a ceiling the pack sets (below); the older policies stay where they are.

**Added 30 Dec 2026 (what an agency may give away, owner decision of that day):** the pack says how far an agency's own
permits go, in `access/offers.d/<area>.yaml`: `{ records, roles, actions, reach }`, the widest of each. A permit of the
overlay that no single row covers is refused (`access.overlay_not_offered`), when it is published or restored, in the
upgrade dry run on the new pack, and where the stored overlay is applied. The tutoring pack offers its coordinators,
remote coordinators and referents the sites, classes and rooms of their own units, and the partners, programmes, media
and lists, which sit in no unit; its coordinators the periods of their units and the service types; its tutors the sight
of classes and rooms. Records with no row take no permit: people, their sessions, reports, calls and messages, health
answers, background checks, memberships, invitations, settings. A forbid only takes away and needs no row. The offers
limit the agency, not the pack, and no setting changes them.

**Added 24 Dec 2026 (lists):** an access attribute may be a list of the record: `kind: list` on a multi-select with
options, `Set<String>` in the schema. A policy asks it `contains("x")` or `isEmpty()`; a comparison, `containsAny`
or `containsAll` is an unknown shape and denies. An optional list is read under
`if resource has <attr> then … else …` (strict validation refuses `!(resource has <attr>) || …`). A policy that opens a
record to the roles its own list names has one permit per role, each under that role's head with the role's name as a
literal: the principal carries no list of its roles, so the baseline rule above still holds.
**Added 23 Dec 2026 (who creates which kind):** an agency lists, per kind of person, the roles that create it
(`create.by_role` of a blueprint, one tenant setting per option of a closed list; kernel `creators`). The policies stay
the ceiling: a create needs the policies' yes for the caller with all their roles, so a published `forbid` keeps
holding, and for the caller holding only their listed ones, so an unlisted role lends no reach. A change of the kind is
judged as a create of the new one. A tenant's own policy that lets another role create people now also needs that role
listed. The page of what each role may do counts the lists in. A tutor, once listed among who adds pupils, adds one
without an account at a site where they tutor, and does not read them (25 Dec 2026, k-tutor-adds-pupil); the
department, the programme and who follows the pupil, which open a person beyond the site, stay with the staff. A remote coordinator, once listed,
adds a tutor, a pupil or a parent who takes part at a distance only (29 Dec 2026, owner decision D157), across the
agency or at their sites as `people.read_scopes` says, under the same limits: no existing account, no closed record,
nothing that opens the person beyond the site. A right on a new record (`person_rights`, below) is given only by who may
change that record. How far a listed role reads, when it creates, is the agency's own word, not the pack's. The limit is
on the create: someone who also staffs the site changes the person afterwards by that role. Tenant-made roles
(k-roles-tenant) can be listed the same way, without a second mechanism.

**Added 28 Dec 2026 (who does what with which kind, k-session-planning-rights):** the same rule for more than a create
and for a kind that takes several fields to say: `access.doers` of a blueprint names the fields (a session's kind and
mode) and one setting per act, for its create, its commands and the fields an update changes, with
`role:value:value` entries (kernel `doers`). The policies are asked for the caller holding only the listed roles, on
every path that writes and for the row flags; automations are not held to it. An act without a setting is the policies'
alone. What a write's cascades do to related records is not asked the lists again: the first record decides (a group
session and its parts), under the policies. As with `create.by_role`, a tenant's own policy that lets another role do
such an act now also needs that role listed; the lists take the pack's staff roles and tutors, not every role. The page of what each role may do counts the create's list in; it does not tell commands apart.

**Added 28 Dec 2026 (a role that edits by some acts alone, k-session-planning-rights):** `access.doers.only` names roles
whose `edit` counts only for the acts a list names them for on that kind of record: every other question of `edit`,
flags included, is asked as if they did not hold the role. `along` names what such an act writes beside its fields.
`only_with` names one more list such a role must be on (a series is changed by who plans its sessions). A cascade counts
the roles listed for the record it starts from, and nobody else.
`create.beside` names roles that create a record only in the unit of work that creates the one it belongs to. Both hold
whatever a tenant's own policies permit those roles. The page of what each role may do says "never" for the plain edit
and create of such a role.

**Added 27 Dec 2026 (a right given to one person, k-tutor-creates-pupil):** a list or a site setting says what a role
may do; staff also give one holder a right on that person's own record (`access.person_rights` of a blueprint: a
`bool` field per right, the kinds of record that give it and the roles that carry it). A caller holds the right in
those roles only, when a record of theirs of one of those kinds, with no closed status (`person_status`), sets the
field. Policies read it as `Role::"<role>".rights.contains("<field>")` under that role's own head, like `reads`. The
person never gives it to themself: the field is in no `self_update` (checked at load), and on the row as a write leaves
it, where its person is the caller and the right is on, a write that changes the person, the kind or the right is
refused as `field.own_right` whatever the caller may edit. So a coordinator who also tutors neither sets it on their
record nor links to themself a record that has it. The pack's first right is `adds_pupils`: a listed tutor adds a pupil only once
staff set it on their tutor record. Bringing a pupil in at their own session (ADR 006, a person someone brings in) asks the
same access rules: the session's `occurrence.provider_adds_people` is not asked there, as it would open the add of
anyone who exists to every tutor of the site; it still holds for that add.

**Accepted 26 Dec 2026 by the owner (k-policy-overlay):** a tenant's policies are an
**addition** to the pack's set, not a replacement.
- *Why.* Today a tenant's latest `access_policies` row replaces the whole pack set (`Kernel::engine`,
  `with_policies(src)`). A tenant that wants one more permit must copy the pack set, and a later pack fix (a narrower
  permit, a new forbid) never reaches that copy. Five of the eight gaps of the permission triage (SES-7, CR-5,
  SESP-1, CRP-1 and the site half of USRP-1) are "one more permit for one role", so they all need the copy today.
- *The set a request uses* is the pack's set with the tenant's overlay added: one `PolicySet`, the tenant's
  policies renamed under their own prefix so ids never collide. Both are validated strictly together, with the
  role-attribute check and the internal-read check (both above) on the union. A pack upgrade changes the
  pack half for every tenant at once; the overlay is untouched.
- *What is stored, and who writes it.* Admins never write Cedar (Consequences below holds). An overlay is a list of
  structured grants, each `{effect: permit | forbid, role, action, entity, reach: unit | all, fields?}`, with `role`
  a pack role, `action` one of the pack's actions on `entity`, and `fields` a subset of the entity's fields for
  `view` and `edit`. The kernel compiles each grant to one Cedar policy (`reach: unit` adds the same unit condition
  the pack's unit permits use); the text is compiled from the stored grants on the running pack and shown
  read-only. The row's `source` stays empty, so a binary that predates `kind` reads an empty set and refuses that
  tenant everything rather than apply the grants without the pack's forbids. Cedar text itself
  stays the pack's, written by its authors and reviewed with it. A grant naming a kernel-granted action
  (`view_internal`, `view_self`, `self_update`, `view_guardian`, `guardian_update`, `view_contact`, `erase`) is
  refused (`access.overlay_kernel_action`): those come from the pack's own policies only, as said above. The first code (`kernel::policy_overlay`)
  takes grants without `fields`, on whole records; `fields` follows in a later branch.
- *What an overlay may hold.* Permits and forbids. A forbid only narrows, so it needs no reach check of its own, but
  it passes the residual check too (a forbid Cedar cannot translate would make the role's lists unanswerable). A
  permit is held to every check a published set has today, on the union: no person named by id, strict schema
  validation, a translatable residual (`check_publishable`) probed for every role of the union, not only those the
  overlay names (a permit can change another role's residual through a shared entity), internal fields only through
  `view_internal`. Charging (`unit_unlimited_roles`) is derived from the union, so a tenant permit that is not limited
  to a unit charges its role exactly as a pack permit would, and a tenant forbid that tests a role ends the baseline
  exemption as one in the pack does. Guards, masks, four-eyes and `subject_only` stay kernel checks outside Cedar, so
  no overlay widens them.
- *Stored and published as config* (ADR 029 item 6): the overlay is a tenant config entry with a draft, a reason,
  versions and restore, published through the same publish checks plus the ones above, by an admin who manages every
  org unit (as `publish_policies` requires today). Publishing or restoring an overlay never asks the tenant's live
  set: the caller's right is the kernel's check (an admin who manages every org unit) evaluated on the pack's set
  alone, so an overlay that forbids Settings `edit`, or a union that no longer compiles, cannot lock its own repair
  out. A route (`routes.yaml`) and a registry entry let the console show
  and edit it. `publish_policies` becomes the kernel half of that publish. (Code, branch 2: `policy_overlay_store`
  and `/v1/settings/access/overlay`, its versions, `publish` and `restore`, each version with its reason, who
  published it and the version a restore brought back; at most `access.overlay_max_grants` grants, a platform and
  pack limit. The caller is checked before the version is read. The draft comes with the console.)
- *When the union stops being valid.* A pack upgrade can break an untouched overlay: a field a grant names is
  dropped, or the pack permit that made a grant legal goes. Three rules:
  - (a) Before an upgrade goes live, every tenant's stored overlay is compiled and checked (`check_publishable`) on
    the new pack's set, beside ADR 029 item 6's dry run. One failing overlay stops the upgrade; the report names the
    tenant and the grant. The pack's authors fix the pack, or that tenant's admin removes the grant first. When that
    admin does not answer, the operator's way on is the first: the upgrade waits and the pack's authors change the
    candidate so the grant stays valid (or ship the change under a later version); an operator never edits a
    tenant's overlay, which would be an access change no admin of the agency made. (Code: the dry run's
    `access_refused` finding per tenant; the gate over every tenant comes with the overlay's route.) An overlay's
    check translates only the tables and actions its grants name, and the loader validates a candidate without
    translating it, so the candidate's own set is checked too, once per upgrade and the same for every tenant: on the
    tables and actions its added or changed policies name (every table and action when one names no action or no
    entity type; a list of actions names each one, since the schema declares no action groups), every role a probe
    (`upgrade.pack_access_refused`, `pack_upgrade::pack_access`, also in `pack-upgrade-dry-run`). It is reported when
    the live pack passes on those same tables and actions: a live failure elsewhere hides nothing, one the live pack
    already has there is not reported again. The check can take seconds on a whole set, so it runs once per candidate
    off the threads that serve requests. Not checked: a change of a blueprint's access map alone (an attribute or a
    closure), with the policies unchanged: such a candidate loads, and that table's readers are refused once it is live.
    The live pack's own load has the same gap.
  - (b) At run time a union that fails to compile or validate refuses that tenant's requests (`access.forbidden`)
    and never drops the overlay: dropping it would lose its forbids and widen access. The kernel has no log of its
    own: the reason is what the gate above and the overlay's publish check answer.
  - (c) The repair path stays open: by the rule above, publishing or restoring an overlay is checked on the pack's
    set alone, so the tenant's admin can remove the broken grant while every other request is refused.
- *The existing rows.* A stored row today is a whole set, and some may leave pack permits out on purpose: read as an
  addition it would widen that tenant. So a row carries its kind, a column whose default is `replace`, so a row an
  old binary writes during the rollout keeps today's meaning; the migration marks every existing row `replace`, and
  every new publish writes `add`. A `replace` row stays readable but can no longer be published or restored (in ADR
  029 a restore is a publish of the old version, so restoring one would bring the stale copy back); the console shows
  such a tenant as "on its own copy" until an admin publishes an overlay, which ends the copy.
  No row is rewritten in place.
- *Tests and mutations* (one per protection): a pack fix reaches a tenant with an overlay; an overlay naming a person
  or reading an internal field is refused; a grant naming a kernel-granted action is refused; another tenant's
  decisions are unchanged; a `replace` row keeps narrowing and its restore is refused; an overlay permit not limited
  to a unit charges its role. For the broken union: an upgrade that drops a field a stored grant names is stopped
  before it goes live and names the tenant; a tenant whose union no longer compiles is refused everything, its
  overlay still stored; its admin publishes the repair while the union is broken, and an overlay forbidding Settings
  `edit` does not stop that publish.
- *Out of scope.* New attribute kinds (USRP-1's remote half can use a list attribute, added above, or a derived
  boolean: the pack's choice), `mode` on series, participations and reports (pack work), and tenant roles
  (k-roles-tenant, which grants through this same store rather than a second one).

**Added 23 Dec 2026 (who reads a health answer):** the agency lists, per delivery mode of the person, the roles that
read a record about that person (`access.readers` of a blueprint, one tenant setting of `mode:role` entries; kernel
`readers`).
- The answer is a record of its own, not an internal field: `view_internal` is one grant for all of a person's internal
  fields, and could not separate this one.
- The condition is added where every decision on a table is made (`Kernel::residual`), so lists, totals, filters,
  exports, history, lookups and writes all follow. Policies stay the ceiling twice: on the record, and on the person,
  whom each listed role must read by itself. A parent reads as the guardian of their own child.
- The person's modes are read live, by a sub-select, never copied. Several modes: who is listed for any of them reads.
  None set: judged as the mode the blueprint names (`unset`), the stricter one.
- Nobody lets themselves in by changing the person: an update after which its writer would read that person's answers,
  and did not before, is refused with 403, whichever field it changes and whether an answer exists or not. The price:
  a mode is added by someone who reads the answers already, at first a manager for a remote pupil or one with no mode
  set. An agency that lists no role for both modes leaves nobody to move a person between them.
- Other records' lists show it (a lookup, a count) only when every mode of the person is one the agency shows.
- The setting is read once per session; a list that was not read is empty and opens nothing. A renderer outside the
  kernel's own queries refuses the condition.
- Published policies are still judged under the lists: a tenant's policy cannot widen them.

## Alternatives considered

- OpenFGA or SpiceDB for everything: excellent for relationships, weaker for attribute conditions and field rules.
- Hand-coded RBAC: fast to start, impossible to configure per agency.
- For the tenant overlay: a tenant copy kept in step by a merge tool at each pack upgrade. Refused: a fix to the pack
  still waits on every tenant's merge, and a merge conflict on access is the worst place to ask an admin to choose.
- For the tenant overlay: permits only. Refused: a tenant that wants less than the pack would still need a copy.

## Consequences

- S2: 0 differences between SQL lists and per-record decisions over 2 M decisions (20 principals × 100,000 records), 0 cross-tenant rows, translation 0.29 ms p50 / 0.84 ms p95 uncached. See `spikes/s2-cedar/RESULTS.md`.
- The feature is experimental: the version is pinned and the S2 property test runs in CI on every Cedar upgrade.
- The translator returns always / never / conditional plus a condition tree, so our own planner could replace TPE later without changing callers.
- Admins never write free-text policy; only structured role inputs.
- References follow the target's view: a `ref` field may only point at a record the caller can view, and a target
  outside it is "not found" (404), existing or not. Org units are records too (the pack's org-unit entity), so a
  caller's org reach is a declared view policy, not a kernel special case.
- A reference's stored label (read model, H8) is a copy of the target's display, or of one visible, non-json,
  non-internal field of it, and never shows more than the target would: on every read it is returned only when the target is in the reader's view (the same residual as
  the target's own list), else null, and search, filter, grouping and sort use that masked value. The reference
  itself (the id) stays a field of the referencing record. Computed columns may not read labels, since a stored
  generated value cannot be masked per reader. Counts of related records are counted under the caller's view of
  the related entity.

- **Field masks (amendment, 29 Nov 2026).** A blueprint may declare fields internal (`access.internal`), such as
  staff identity or an internal review note on a record a family may read. A reader sees them only where Cedar
  permits the fourth kernel action, `view_internal`, on that record. One rule throughout: an
  answer never varies with data the caller cannot see.
  - *Reads.* Everywhere else they read as null, in every read path: the record, lists, CSV exports, previews and a
    write's answer, a module's read as its principal, and reports built on those reads (the daily digest counts no
    returned section it cannot show). The projection renders `CASE WHEN <view_internal on the row> THEN field END`
    on the row itself; search, plain and typed filters, grouped counts and sorts read the same masked value, so a
    term on a hidden field matches nothing and a sort on it orders nothing. The record's history then shows no
    command inputs (a return's reason and detail are that same review), no entry of a write that may set an
    internal field (a return's time is the hidden `returned_at`) and no entry of the same transaction (an
    automation's run entry after its command); the page is counted after that filter.
  - *Writes.* A write by a caller without `view_internal` on the record is refused (`field.hidden`, 403) when it
    sets an internal field or one of its checks reads one (a guard, a lock, a record rule, a command's subject
    field or `set`, a relation keyed by it, a dependent's rule reading it through a relation where the write
    changes what that rule reads; a record rule with `on_set` only on a write that names one of its fields, as it
    runs only then, and one with a `when`, which reads visible fields only, on the rows it names alone, judged on the
    row as written; on a create, what a rule reads counts only where the create gives the field a value, by name, a
    default, a stamp or a parent's copy, as any other is empty on the new row and the caller knows it), right after the record is found visible and before any check reads the stored
    value: the same answer whatever the field holds. Checks that read a related record's internal field
    (`related.<rel>.<field>`) are refused the same way where the caller may see that record but not
    `view_internal` it: through a relation read with the caller's rights, a record they cannot see is not found
    there, as everywhere; through one read with the kernel's rights, every linked record counts. A create is
    decided on the inserted row, before its rules. A write of a column of a unique index naming an internal field
    is refused `field.hidden` before the statement, duplicate or not, for a caller whose `view_internal` grant
    does not cover every row of the tenant (whether it meets a duplicate would tell the hidden value), on a
    create, an update and a command. The action flags (`_can`) follow the same rule, decided before any lock or
    guard reads the masked row: where the write would answer `field.hidden`, the flag is off on every row.
  - *Kernel reads.* The kernel's own reads (the write path's current row and returned row, rules, guards, label
    cascades, automations) see the stored values; only the caller's answer is masked. `view_internal` is granted
    to staff and to the module principals that read those fields. Fail closed: a new role sees no internal field
    until a policy grants it.
  - *Names of an internal reference.* The label of an internal reference, and the list labels of an internal ref list,
    must be in `access.internal` too, checked at load. They show only where the reader may `view_internal` the row and
    also sees the target; a read without masks shows none (k-report-option-labels). A `self_view`,
    `guardian_view` or `contact_view` that shows such a name shows its reference too, checked at load.
  - *A lookup of an internal field (G-PCW-8, 29 Dec 2026).* A lookup may show an internal field of its target (a
    membership's person's email and phone). On each row it reads `CASE WHEN <the reader's staff view of the field on
    the looked-up row> THEN field END`, inside the read that already holds the reader's `view` of the target: the
    staff view is `view_internal`, or `view_contact` for a field of `contact_view` (k-read-scopes), as on the record
    itself. Null where the reader may view the target but not read the field there, and where they may not view it.
    Never wider than staff's read of the record: the target's `self_view` and `guardian_view` are not taken into a
    lookup (a person reads their own contact on their record, not through others' rows), nor `read: kernel` or
    `shown_to`, which show a display only (refused at load unless the person shares the field). Every read of the
    lookup (the list, its sort, filter and search terms, probes) renders that same masked value; on top, a list may
    not search, filter or sort on it (checked at load), so no declared list ever works on a value most readers see as
    null.
  - *Not internal.* The lifecycle field, a variant field, a field of the display template and a field a computed
    column reads cannot be internal (each is shown or stored in answers no mask can reach), checked at load; nor a
    field an overlap rule reads (it answers from other rows' values), a message payload carries (the loader
    cannot prove the recipient's `view_internal`), another entity's count `by` or a
    relation's `to` key on its target (each would show which record a hidden reference points at). An
    automation's run is on its record's trail: one whose trigger follows an internal field (an instant from it, a
    change of it, of any field or of a field a write that may set it also writes, a command or a state reached by
    such a write; one that follows such a command and only sends messages, each to one person an internal field of the
    record names, loads, and the history keeps its runs from a reader without `view_internal`) or whose condition or
    fan-out filter reads one (or whose condition reads the changed fields) is refused at load, and so is a cascade that
    follows such a write onto related records (a command cascade, a copied field, a rederive) or writes a hidden field
    of its target (a `run` that sets or checks one there, a copy onto one) or whose `when` reads one there, by name or
    by using the record whole (which records it writes would tell it). One exception (27 Dec 2026): an automation
    declared `internal` may read its record's internal fields in its condition, and be started by a change of them. Its run entries are left out of the history
    of a reader without `view_internal`, its messages are held from whoever may not `view_internal` the record when they
    are sent and in every list of messages when it is read, and it runs no command and writes to no address of its record. What the kernel computes and shows every
    reader reads none either: a derived state's rule or `at`, an instant, a timer, a participation; nor does a
    command's `set` copy one into a visible field.
  - *Policies.* A policy whose condition reads a resource attribute mapped to an internal field is refused, at load
    and at a tenant's publish: a permit for `view`, `edit` or `create` unless the same head is granted
    `view_internal` under the same condition (the tutor's own sections: view, edit and view_internal on
    `resource.author == principal`); any forbid; a `view_internal` grant reading it other than as the caller's own
    (`== principal`, a role's own scope, children or units).
  - *Self view (amendment, 1 Dec 2026, G6).* `access.self_view { by, fields }` names a `User` attribute and some
    internal fields: their mask is `view_internal` OR (`view_self` AND `by` = the caller), on every read path (record,
    list, export); `view_self` is a fifth kernel action, granted by a pack's self policies only, so no other `view`
    grant lends a person their own fields; the other internal fields keep the plain mask, and history entries of writes
    that may set an internal field stay hidden from a reader without `view_internal`. The fields are read by no list
    sort (checked at load). A list may filter on them (owner decision V, 26 Dec 2026, G-PCW-17) and search them: a term
    on one, or a search, matches only rows where the field reads unmasked to the caller, under this view's mask, so it never
    answers from a value the reader sees as null. A filter field also groups and counts (`count?by=`, `?distinct=`):
    those read under the same mask, so a masked place counts as empty, never by its value.
    A role's `units` (the org units of the caller's memberships in that role)
    lets a self policy hold only while the membership does: read as `Role::"x".units.contains(resource.attr)` (that unit
    exactly), only under the head that binds the role.
  - *Self edit and "mine" (amendment, 1 Dec 2026, G6 second half and G86).* `access.self_update { by, fields }` names
    a `User` attribute and some fields a plain update sets: an update that sets only those fields runs under `edit`
    OR (`self_update` AND `by` = the caller acting as themself: a user cause, no acting-for), with the row still in
    the caller's `view` and every other check of a plain update unchanged; any other field needs `edit` (a visible
    record the caller may not change answers 403, as before). `self_update` is a sixth kernel action, granted by a
    pack's self policies only. Checked at load: never an access attribute's field (a self edit changes neither who
    sees the record nor whose it is), and an internal field only if `self_view` shows it to the same person; a
    person writes, and reads in the write's answer, exactly the `self_view` fields they read. A list or record read
    with `self=true` is narrowed to the rows whose person attribute (`self_view`'s or `self_update`'s `by`) is the
    caller, inside their view: another person's record reads as not found; an entity without one refuses it
    (`list.no_self`).
  - *A person's own answers (amendment, 27 Dec 2026, k-onboarding-own-answers).* `self_update.until { set, fields,
    open }` makes some of its fields the person's only for a while: the self grant reaches them only on a row whose
    `set` column holds no value (a residual condition, `Cond::Unset`, so a write and the `_can` flags read the same
    rows), and only those the agency lists under the `text_list` key `open`, read in the write's transaction. Once
    `set` holds a value (the tutoring pack: `record_validated_on`) they need `edit` again; the other self fields stay
    the person's. Each write is judged on the fields it sends: one that mixes a closed answer with a name needs `edit`.
    The flag `self_update` stays the fields outside `until`; `self_answers` is the open ones of `until`. A form that
    asks both opens each kind by its own flag, draws the closed ones as stored, and sends an answer only when the person
    changed it: which of the answers the agency keeps for staff is the write's to refuse. Checked at load: `set` a field
    outside the grant, `fields` some of the grant's, `open` a `text_list` key whose `allowed` are among them, none of
    them `own_only`, and no field outside `until` whose form rules clear one inside (it could never be saved once they
    close). The form rules (ADR 033) judge these answers as they judge staff's: an answer they clear, not one the person
    sent, is the person's to clear whether or not the agency opens it. A choice that depends on an answer the person
    changes (ADR 035) and no longer fits it may be sent empty in the same write, whoever makes that choice otherwise:
    kept, the write is refused (`field.choice_outdated`) and the person could never save. Another choice, an empty one
    that still fits, or one emptied without that change stays with `edit`.
  - *Guardian view (amendment, 22 Dec 2026, f-guardian-child).* `access.guardian_view { by, fields }` names a `User`
    attribute and some internal fields, held to the same load checks as `self_view`: their mask is `view_internal` OR
    (`view_guardian` AND `by` is one of the caller's children, `PrincipalInfo::all_children`), on every read path. A
    list filter's term on a field of this view matches under `view_internal` (or `self_view`'s mask) only: a guardian
    reads the rows this view widens as a summary, where such a filter is refused. A
    field in both views shows under either. For a reader who may read a row as a summary only (G41), these fields
    also show where the guardian mask does. `view_guardian` is an eighth kernel action, granted by a pack's guardian
    policies only, so the kernel's binding to the caller's own children holds whatever rows a policy grants it on.
    Writes follow the reads (24 Dec 2026): a caller writes the internal fields of one view they read on that row, the
    `self_view` ones as its own person or the `guardian_view` ones as a guardian of its person, and every other
    internal field still needs `view_internal` (`field.hidden`). On a create that binding is to the row as written, so
    a guardian writes these fields only on the record of a person already listed as their child.
    A person's records of one kind close their access together (k-access-end), so a create that gives a person
    another record of a kind they hold is kept only where the caller may `edit` every one they hold (409
    `identity.kind_held` otherwise): a guardian who reads their child's record never reopens what staff closed.
    A guardian edit (`access.guardian_update`, 24 Dec 2026): a guardian changes the fields a blueprint lists for their
    child, under the pack's `guardian_update` grant, which the kernel binds to the caller's own children, acting as
    themself, and to an update that sets nothing else. It reaches a row they read only as a summary (G41), and holds
    the write to what they read. A field outside the summary and `guardian_view` is refused `field.hidden`, whether
    the write sets it or a lock, rule or form rule reads it. The answer is the row as they read it, with its
    `version`, which the write must name. Its fields are never an access attribute's, so the edit moves no record.
    A short-name rule (`shorten`) is left out of that count: its `by` field may be one the guardian does not read,
    and then their name change is refused with that rule's own reason.
    Once the record is validated (`self_update.until`: its `set` column holds a value), the `until` fields are staff's
    again for a guardian as for the person: the grant no longer reaches that row for them, and the row's
    `_can.guardian_update` flag is off.
  - *Names on a record's own people (amendment, 23 Dec 2026, f-messages-session).* A lookup's `shown_to` lists people
    its record names, by a uuid field holding a user id and the role they are named in: `{ field: f, role: r }` (the
    person in `f`, while they hold role `r`) or `{ guardians_of: f, role: r }` (whoever lists the person in `f` among
    the children of their role `r`). On a record they may view, those readers read the target's display whatever their
    view of the target; every other reader keeps their own view of it. It is `read: kernel` for named readers only,
    with the same load checks (the display only, every field of it in the target's `access.summary`), for a person's
    name only, by a field the access map reads as a user and no reader has masked. It gives no other field and no view
    of the target's record.
    Whoever may create such records (any `create` permit on the entity) gains nothing from `shown_to`, whatever else
    they are: they choose the people on the record, so they could read anyone's name by naming themselves beside them.
    A coordinator who is also a tutor therefore keeps their own view of people, as before.
    The tutoring pack uses it on sessions and pairs: the pupil and their guardians read the tutor's name, the tutor
    reads the pupil's. A coordinator whose scope the person is out of gains nothing. Messages follow the same labels.
    An entry may depend on the agency's settings: `setting: { key, value }` (only while the list holds the value),
    `from: { field, key }` (from so many hours before a time of the record) and `until: { field, key }` (until so many
    days after one), and with it `over: { last_day, zone, state }` for a record that may end before that time: the days
    then count from the end of its last local day if that is earlier, and in that state the name is gone as soon as
    there is a limit (a series, whose `horizon_end` is its period's end). The tutoring pack's four, each with the default of today's screens: `names.provider_past_days` (-1:
    past sessions and ended pairs keep the pupil's name), `names.supervisor_sees` (both names, on the pairs they are
    named on), `names.substitute_sees` (none) and `names.substitute_window_hours` (24). None opens a record: a referent
    reads no session, and a substitute has the session from 24 hours before it starts until it ends.
    They decide the labels of the session and the pair only. A session's participant list (`participation.party_label`,
    `read: kernel`) still names the pupil to its tutor after the end, whatever `names.provider_past_days` says.
    Left as it was: whoever creates a session or a pair may still name a person they do not see on it.
  - *A role ends (amendment, 22 Dec 2026, k-access-end).* `memberships.ends_at` (null: none) ends a role. From then
    on it gives no right and no address: every read of memberships that grants (the principal's roles, scopes,
    units and children, sign-in, a writer's or inviter's own reach, an invitee inside a unit, visible members,
    guardians reached by messages, a relation into memberships such as a pair's eligibility) counts live rows only,
    judged at the kernel clock's time (`principal::live!`, `Kernel::live_memberships`). A read that limits a right
    (is the subject a tenant-wide admin, does a writer reach every membership of a person) keeps every row and fails
    closed. Only the kernel's `end` cuts a live role short (`POST /v1/memberships/{id}/end`, for a writer who could
    grant the row, held to the same reach); no update or command changes `ends_at` (`field.not_updatable`). The agency's last lasting tenant-wide admin is kept
    (`membership.last_admin`, ends of admin rows one at a time per tenant): lasting means no end set and a record that is
    not closed (`access.person_status` below; k-last-admin-closed, 26 Dec 2026).
  - *Access closes with a person's status (amendment, 23 Dec 2026, k-access-end).* A blueprint may declare
    `access.person_status { by, field, closed, kind, roles }`: the person attribute, a text field with options and
    the values that close access, a kind field, and the roles each kind carries. When every row a person has of one
    kind holds a closed value, they lose that kind's roles (their memberships in them, with scopes, units and
    children, and so anyone they acted for); their other roles stay. Pair eligibility (a relation's provider roles,
    read from memberships) is not closed by a status: a suspended tutor stays eligible until their role ends. A tutor who is also a parent, suspended as a tutor, is still a parent.
    With no role left, every kernel call they make answers 403 `identity.access_closed`, whatever token they hold,
    and nobody acts for them (`auth.acting_for_not_allowed`). One open row of a kind keeps its roles; a person with
    no such row (staff without one, a new account) loses nothing. Every option of the kind field must carry a role,
    or the blueprint is refused at load, so no kind stays open by omission. Tutoring closes `suspended` and
    `archived`, never `pre_registered`, so a person still finishes joining.
    The roles lost are lost to a writer's own reach too (kernel `reach`): beside an open role they hand out, delegate
    and change nothing for the whole tenant through the closed one, and an invitation they made links nobody while
    their record is closed (k-closed-role-reach, 26 Dec 2026).
  - *A contact its person shares (amendment, 24 Dec 2026, G-PCM2-CONTACTS).* A lookup may show one field of a person,
    an internal one included, to the people `shown_to` names, by that person's own choice: `shared_by` names a bool
    field of theirs and `states` the states of the record in which it holds. Everyone else reads null in that column,
    whatever their view of the person: staff read the contact on the person's own record, as before. The choice is an
    `access.own_only` field: off at first, never set by a create, a copy or a command, and changed by nobody but the
    record's own person acting as themself (`field.own_person_only`, 403), however much of the record they may edit.
    The tutoring pack uses it for a tutor's phone and email address, each on its own, read by the pupil and their
    guardians on an active pair; a paused or ended pair shows neither. Those readers also read the referent's name.
    `where` says which of a person's records counts: a tutor who is also a guardian shares by their tutor record.
  - *How far a role reads people (amendment, 25 Dec 2026, k-read-scopes).* The tenant's setting `people.read_scopes`
    lists `role:scope` entries. The kernel only hands them to the policies, as `Role::"<role>".reads`; the pack's
    policies say what each word opens, so lists, counts, exports, lookups, history, the record and the access page
    follow one rule. A membership may also name `groups` (ids, `Role::"<role>".groups`; programmes in the tutoring
    pack) and `areas` (words, `.areas`; departments): `reach` holds both inside the granter's own, or to a granter of
    every unit. An access attribute may be `through` a field naming a person's record (`on: id`), for the account
    behind it: who follows someone. `managed` reads the pairs someone follows too (their referent), and `programmes` the
    sessions of the programme, as records: its call (joining, watching, who watched, the board) stays with who reads
    the session without the list (`Kernel::reads_without_lists`, asked by the join rules). A field event is not among
    them: its record holds its budget, so it stays with its site.
    Authority over such a person counts as reaching the records of who they follow.
    A role reads what any of its scopes reaches; an empty list, or a person without the field, matches nothing. At
    first `coordinator:site` and `remote_coordinator:agency`, as before the setting. Beyond the site is `view` alone:
    no `view_internal`, no change, and no record that only listed roles read (`access.readers`), which follow the
    pack's own scopes.
  - *Contacts beyond the site (amendment, 26 Dec 2026, owner decision).* `access.contact_view` names internal fields
    that say how to reach a person (email and phone in the tutoring pack). They show under `view_internal` or
    `view_contact`, a ninth kernel action. The pack grants it to each role for the people that role reads, staff and
    archived records included, while the agency's list gives the role `contacts`; someone read in another role shows
    none by it. The pack's own list has it for every role. An agency that already saved a list keeps it as it is: its
    roles see contacts beyond the site once it adds the entry. Reading only: a write still needs `view_internal`,
    its answer shows what a read does, and one that gives a person a contact its writer reads on someone else is refused
    as it is for the site. A history leaves out the changes that touched them, and the load checks of `self_view` hold
    (no list filters, sorts or searches them). Special-needs answers stay with the site (same decision).
  - *Which pairs a coordinator reads (amendment, 25 Dec 2026, k-pair-lifecycle).* The same door, with a second list: the
    tenant's setting `access.read_scopes` adds its words to `Role::"<role>".reads`. With `coordinator:site_pairs`, the
    pack's value, a coordinator reads every pair of their sites; without it, those they are the referent of.
    `access.hidden_types` (`coordinator:id` entries; the key's `allowed` names the roles that have it) names service
    types, read as `Role::"<role>".hides`, whose pairs a coordinator does not read. Both only narrow what the policy
    opens; planning a pair (`create`) stays the coordinator's. Handing over a pair they would no longer read is the
    manager's: nobody moves a record out of their own reach, so `change_referent` is refused and its `_can` is off.
- An assessment of someone who serves a commitment is the person's own to write (26 Dec 2026, k-assessments-auto). A
  coordinator of their site writes it for them where the agency lists coordinators (`volunteer_assessment.filled_by`,
  the `roles_key` of the two commands that write). Staff decide, never on their own; one a coordinator submitted is
  decided by a manager, never by whoever submitted it, and stays deleted once a manager deletes it. The rule follows who
  submitted: a coordinator who wrote lines for the person may decide on it once the person has submitted it, and so
  answers for it. A deleted one is hidden from the person. It opens by itself under its own principal
  (`system_commitment_moments`), which views people, roles, sites and periods, creates, and changes nothing. Four more
  kinds are staff's (k-assessment-kinds): each names its writer (`written_by`, a role the agency lets write that kind),
  who alone writes it. An unfinished one goes to another writer (`hand_over`) by a manager who is not its writer; the
  rules on the writer are judged as on a create. The record keeps who wrote before (`former_writers`), and none of them
  decides on it either. Every decision on it is made by a manager who did not write it. Nobody opens one about themselves
  (`create.not_caller`: refused before any read, so a duplicate tells them nothing). It is read by its writer, managers
  and who coordinates its site, and by the person it is about once validated, whatever other role they hold.
- A report section may be handed in for its author by a role the agency lists (`report.handed_in_by`, none by default),
  never by the author that way. Whoever did is recorded beside the author and neither of the two validates, observes,
  returns, reopens or deletes it. Only a return or a reopening clears the
  record: the author's own hand-in writes no internal field, so a family still reads it in the history.
- A background check is written by the tutor alone and decided by staff in scope (26 Dec 2026, k-background-check):
  staff hold `edit` for their decisions, so the entry has no plain update and its one command is `subject_only`; every
  decision refuses the person themselves, whatever other role they hold. The record keeps the result (which document,
  its date, who decided and when), never a number, a copy or free text.
- A record rule may judge a person by a record about them the writer cannot see (`read: facts`, 26 Dec,
  k-background-check: is this tutor's check in force?). The writer names the person, so the answer is kept small, all
  checked at load: one record by a unique field, only the bool, date or time fields listed in `shows` and none
  internal, each named (`related.<name>.<field>`, nothing that could reach another), read by record rules with
  `on_set` only. Such a rule may be asked again when a related record changes (`also_on`: a session that moves asks
  for each person who delivers it), with the kernel's rights, as an invariant is. Whoever may plan a session with a
  tutor can so learn that their check does not hold, never why, nor which document; where the check must hold to the
  session's start (`to_the_day`), trying dates also tells when it ends. A record with its own listed readers
  (`access.readers`) is never read so. Under the writer's own view, staff of a second site could plan nothing with
  that tutor.

- An access attribute may read a label that copies another record's text (`read_model.labels` with a `field`), a column
  of its own kept in step in the same transaction (24 Dec 2026, k-report-v2): a report's sections and scores follow the
  state of their session. Never a display label, nor a copy of another type. It is optional: a row that holds none yet
  has no such attribute, so a policy tests it with `has`. Or, as an attribute of kind `list`, a label that copies a
  multi-select of a closed set (28 Dec 2026, k-programme-window-site): a programme's window with no site is read by
  the roles its programme lists (`programme_roles`), and follows the programme when its roles change.
- A tutor and a pupil read the name of their own school and nothing else of it (30 Dec 2026, owner decision,
  k-own-school-name): `view_summary` on the units where they hold that role, whose summary is the name. It is a right of
  the reader and not a label read as the kernel on people: that would also name the school to every other reader of a
  person who does not see that school. The kind, the parent, the figures and the sheet of the school stay hidden, and a
  filter on them is refused. Staff who also tutor filter as before: on a field outside the name, the list of schools
  leaves out those they know by name only and answers from those they read in full (`access.summary_beside`, a
  declaration of the record; the people a guardian reads as a summary keep the refusal).

- *The tutoring pack's admin is the manager (amendment, 30 Dec 2026, boui/admin-manager; owner decision of 30 Dec on
  the ask of 29 Dec 14:45Z, items 331, 413, 928, 929, 931).* `admin.roles` in `packs/tutoring/config.yaml` is
  `[manager]`, no longer `[coordinator]`. The tenant-wide admin (ADR 029 decision 6: `Settings` edit through
  `resource.editors`, the theme, the screens, publishing the config and the agency's own policies, and every act
  `reach` keeps for an admin role over the whole agency) is a manager with a scope that manages every org unit.
  Coordinators keep what their own grants give them (records of their sites, `view` on `Settings`) and lose the admin
  acts. The manager's record grants stay as they are, so a person who runs the agency and plans its sessions holds
  both memberships. The kernel and server tests seat their admin so (`testkit::bootstrap_admin`). A new agency's first
  member is a manager over its root unit (`platform/create.rs` takes the first of `admin.roles`). An agency created
  before this amendment has a coordinator as its first member and, from it, no admin: nobody in it can name a manager
  (a grant of one is beyond a coordinator's reach) and no platform route adds an admin. An operator gives it one, once,
  by adding a manager row beside each coordinator row over the root unit whose scope holds it (not one held to a
  site: a manager reads the whole agency), same person, unit and scope:
  `INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) SELECT tenant_id, gen_random_uuid(),
  actor_id, org_unit_id, 'manager', scope FROM memberships WHERE tenant_id = $1 AND role = 'coordinator' AND
  ends_at IS NULL AND org_unit_id = (SELECT id FROM org_units WHERE tenant_id = $1 AND parent_id IS NULL) AND
  scope @> to_jsonb(org_unit_id::text)`. The test and demo seeds are seeded from the files this amendment changes,
  so they need no step.
  The coordinators' new grants for activities, partners, sport clubs and media items are a second branch.

## How it is enforced or revisited

Policy tests and analyzer in CI; cross-tenant tests generated per endpoint; decision logs for allow and deny.
