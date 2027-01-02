# 053. Roles an agency makes: a pack role under a name of the agency's own, with fewer rights

- **Status:** proposed (lane K-PPL, k-roles-tenant)
- **Date:** 2027-01-01

## Context

ADR 004 says roles are an agency's data. Today only half of it is true: a membership stores any role name, but the
names that mean something are the pack's seven (`access.role_order`). An agency with a front desk, which reads the
sessions and the pupils and changes neither, makes those people coordinators and hopes, or asks for a pack release.

What exists already: the grant table and the offers (who may be given what), a policy overlay an agency publishes, and
ADR 052, one way for every table an agency may change. What is missing is the role itself.

A role name is not read in one place. The policies name the coordinator more than a hundred times, some thirty
settings list roles, and blueprints test roles in rules and recipients. A new name that none of them knows would hold
nothing where a list gives, and would slip through where a list or a `forbid` takes away.

## Decision

1. **An agency's role is made from one pack role, its base.** It is an entry of the `roles` table, a layer in the sense
   of ADR 052: id, name in each language, base, place in the order, and the rights it keeps.

   ```yaml
   roles:
     - id: agency.front_desk
       label: { en: Front desk, fr: Accueil }
       base: coordinator
       after: referent
       keeps: { Occurrence: [view], Individual: [view, view_contact] }
       hides: [pairs, reports]
   ```

   This is the shape. The id never changes; the name may.
2. **The base is the ceiling.** The role's rights are the base's rights that `keeps` lists, in the scope of the role's
   own memberships, and never more. `keeps` names what stays, not what goes: a right the base gains in a pack upgrade
   does not reach the role unasked. The kernel's own actions (`view_internal`, `view_contact`) are listed like any
   other, so a role can read people without their internal fields. The console starts a new role with all the base
   holds and lets the admin take away.
3. **How it is compiled.** Every permit that can hold through the base, because its head binds it or because its
   condition asks for it (`principal in Role::"coordinator"` inside a `when`, as the special-needs rules do), is
   written again for the agency role. The copy is narrowed to the kinds of record and actions `keeps` lists, and reads
   the role's own `scope`, `units`, `groups` and `areas`. The pack's own permit is left as it is: an agency role never
   satisfies a test of the base in it. A permit with no role in its head is copied under the head of the agency role.
   A permit that asks for no role at all is every member's, and stays. Every `forbid` that names the base, in head or
   condition, names the new role too, whole, whatever `keeps` says. A negated test of the base (`unless`, `!`) in a
   permit takes the role for the base as well, else the role would pass where the base is stopped. The pack's text is
   never changed; the result goes through the checks a pack goes through: strict types, `check_role_attrs`, a residual
   that translates, one probe per role. It is no `forbid` on the role, because a `forbid` would also stop a person who
   holds a second role beside it.
4. **Elsewhere, a list says whether it gives or limits.** Some lists open what no policy holds: who watches a call
   (`video.watch.roles`), who looks with a person's eyes (`assisted.roles`), who reads health answers
   (`health.readers`). Others only narrow or take away. Each setting, and each place of a blueprint that names roles,
   declares `roles: gives` or `roles: limits`; the loader refuses one that says neither.
   - **Limits:** the agency role counts as its base, so a limit holds for it from the first day.
   - **Gives:** the agency role counts only where the list names it by its own id. Counting as the base would hand it
     what `keeps` left out.
   - A list that does both (`access.doers`, `create.by_role`: an act is for the listed roles, under the policies)
     counts as giving: unlisted, the role does not act.

   Both are answered by one kernel function, which takes the sense as an argument. Role names are compared outside Rust
   as well, and each of these places has its way to it:

   | Where | How the agency role is seen |
   |---|---|
   | Rust | the function; a fitness check refuses any other comparison of role names |
   | SQL (who is told, members of a role) | the list bound to the query is widened by the function first; no role name stands in the text |
   | Blueprint expressions over memberships (`m.role`) | the row carries `base` beside `role`, and the expression names one; the loader refuses a bare comparison of `m.role` |
   | Cedar on a record that holds a role (`resource.role`: who may grant what) | the record's `base` is an attribute; the pack's rule on staff roles reads it, so a manager can hand the role out |
   | Who loses which roles with a closed file (`person_status.roles`) | limits: the role goes with its base, so a suspended member of staff keeps nothing |
5. **Which roles may be a base is the pack's word:** `role_bases` beside `access.role_order`. The tutoring pack opens
   the referent, the coordinator and the remote coordinator. Never open, whatever a pack declares: a role of
   `admin.roles`, a role that carries children (`access.children_roles`), a role that holds live pairs, and every
   system role. The loader refuses such a pack.
6. **Nobody gives more than they hold.** To publish the table takes a tenant-wide admin (ADR 052, point 8). Each role is
   also checked against its publisher: the base ranks at or below their highest role. The role's place, `after`, is
   below its base or right beside it, never above. Handing the role out goes through kernel `reach` as for any role:
   rank, scope, and "not limited to a unit" judged on the compiled permits.
   **Its holder hands out nothing.** `reach` compares rank and scope, never rights, so a narrowed role could give away
   its own base, or act for someone who holds more. So create and edit on memberships, invitations and delegations can
   never be kept: the table is refused (`role.hands_out`). The same person may still hand out by another, pack role
   they hold, with that role's rank and scope only: an agency role is no membership `reach` starts from.
7. **Rights beyond the base stay the overlay's.** A grant may name an agency role; the offers are then asked for its
   base. So the widest an agency's role can reach is its base plus what the pack offers that base, and the agency's
   own overlay grants for the base do not pass to the role by themselves. A role with a grant its base lacks is handed
   out by a tenant-wide admin only, since a granter by rank may hold less.
8. **What it hides is a matter of screens.** `hides` takes menu groups and pages away from the role. It is no right:
   the server refuses by `keeps`. The console says so beside the field, and shows a page whose records the role cannot
   read as hidden already.
9. **Taking a role away.** A role with live memberships cannot be deleted: 409 with their number. It can be switched
   off: its memberships then give nothing from the next request, and come back when it is switched on. An id is never
   used again, so the history keeps its meaning. A membership may name only a role that exists and is on.
10. **Draft, preview, publish, history, restore** are ADR 052's. The preview shows, per role, each right before and
    after in the words of the access page, and how many people hold the role. A restore that would drop a role in use is
    refused like a delete.
11. **A pack upgrade.** A role whose base is gone gives nothing and is reported, never mapped to another role. A kept
    right the base no longer has is left out and reported. The dry run says both before the upgrade.

## Walls (tier 1)

- Roles are stored per tenant under forced row-level security and read in the tenant's transaction. An id resolves only
  inside its tenant: the same id in another agency is another role, or none.
- The compiled set is kept by tenant and version, both of the pack and of the layer. A publish moves the version in its
  transaction. A set that does not compile at run time denies for the agency role, and the pack's roles go on.
- The number of roles has a limit, a config key with a declared minimum and maximum: each adds a copy of its base's
  permits to the set.
- An action or a kind of record that `keeps` does not list is refused, on one record and in a list alike, whether the
  pack names the base in the head of a permit or in its condition.
- A list that gives never counts an agency role it does not name.
- The holder of an agency role hands out no role, invitation or delegation by it.

## What it does not do

- **A role with no base**, built right by right. It would have to be added by hand to each list and `forbid`, and the
  one forgotten would be a hole nobody sees.
- **A narrower administrator.** No role is made from the manager, so an agency that wants managers of one mode of
  sessions needs a pack role. That is a separate decision of the owner, since it splits who administers.
- **A role for one person.** That is a right given to a person (ADR 004, 27 Dec).

## Alternatives considered

- **A label on the base role**, the membership keeping `coordinator`. Scopes are joined per role, so a person who is a
  coordinator at one site and at the front desk of another would be a coordinator at both.
- **Cedar text by the agency.** Refused for the overlay already, for the same reasons.
- **`forbid` rows on a copy.** See point 3; and a list of what goes lets every new right of the pack in.

## Consequences

- Every read of a role name goes through one function, and every list of roles says its sense. That is the larger part
  of the work, and it lands first, with no change of behaviour: with no agency role both senses answer as today.
- A new agency role starts outside every list that gives. The console shows those lists beside the role, to add it.
- Then the table and its compilation, then the draft, preview and publish path, then the console's editor
  (`bo-roles-editor`).
- The access page, the assisted view and the audit trail show the role's own name and its base.
- The value labels of `membership.role` come from the pack and from the agency's table together.

## Proof

- For every base and every subset of `keeps` a generator draws: each decision the agency role gets, the base gets too
  in the same scope, over every kind of record and action, on one record and in a list.
- The same decisions against `keeps`: whatever it leaves out is refused, unless a member with no role at all gets it
  too. Comparing with the base alone would stay green on a permit that names the base in its condition.
- Each list that gives, one by one: the base is listed, the role is not, and the role is refused. Each that limits: the
  role is limited.
- Two agencies with the same role id and different rights; a person with the base at one site and the role at another.
- Refused: more than the base, a base not open, a base above the publisher, a place above the base, a role in use
  deleted, a membership in a role that is off, a kept write on memberships, invitations or delegations, a grant or a
  delegation by the holder.
- A mutation for each: the narrowing of a permit by its head, and by its condition; a `forbid` left out for the role; a
  list that gives counting the base; a list that limits not counting it; `person_status.roles` missing the role, so a
  suspended member keeps their access; `reach` starting from an agency role; the publisher's rank; the tenant of the
  lookup; the version in the cache key.

## How it is enforced or revisited

The generator test and the fitness check on role names run in CI. Revisited if an agency needs two bases in one role,
or when a setting gives rather than limits in a way the base's answer does not fit.
