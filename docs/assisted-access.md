# Assisted access: staff open a person's account, with that person's yes

Decided on 22 Dec 2026 ([ADR 042](decisions/042-assisted-access.md); see Decisions), being built since 23 Dec 2026: "Built so far" says what is there.

## What it is for

Someone is stuck on their own page and calls. A staff member asks to open their account, the person accepts on their
own device, and the staff member sees what the person sees for a short time. Today staff can only look at the records
under their own role, or act for someone under a delegation; neither shows the person's own view.

## How it differs from what exists

| | Who looks | Whose rights | Who says yes | Changes |
|---|---|---|---|---|
| Acting for (ADR 004) | guardian, delegate | the caller's own | guardianship or a delegation | yes |
| Support grant (ADR 029) | platform operator | the pack's support role | a second operator when long; the tenant's admins can end it | no |
| **Assisted access** | staff of the same tenant | the person's view, never more | **the person** | no, in the first version |

## Rules

1. **The person decides, on their own sign-in.** A request shows who asks, why and for how long. Accept, refuse, or no
   answer, which lapses. Nobody accepts for someone else: not a guardian, a delegate, the helper or an admin.
2. **Read-only first.** The helper's session answers no to every action but reading, at the one point every policy
   answer passes, and its transaction is read-only. Support grants work this way already, so it is the same code.
   Doing things in the person's name (a signature, a consent, a message) is what made this impersonation.
3. **The helper stays the helper.** The session's actor is the helper; the person is only whose view is computed. Every
   log row names both. No token of the person is ever made.
4. **Never more than either side.** The helper must hold a role the tenant lists for this, and the person must be
   inside that role's reach, as for a delegation. Refused outright: a tenant-wide administrator's account, and anyone
   whose role is above the helper's.
5. **Left out even when the person can see it:** the inbox, sign-in and security settings, other people's private
   fields, and what is only the person's. The pack lists the tables that are shown.
6. **Short, and ended by either side.** A time window per role, a declared key with a minimum and maximum, 30 minutes at
   most. The person ends it with one press; the next request is refused. It ends when either one loses their membership.
7. **Always visible.** The helper works in its own tab under a banner that names the person and the time left. The
   person sees a banner too for as long as it is on, and afterwards a list of who looked, when and at which pages.
8. **Logged before it is read,** one row per request with the grant's id, in the tenant's audit log.

## What it shares with support grants

One table shape (asked, answered, started, ends, ended by), the database's own rules (the one who asks never answers;
never longer than asked), the reading session, and the audit row written first. What differs is who answers and whose
view it is. Two tables, not one with a kind: a mistake in one must not open the other.

The new part is the view: policies are asked with the person's memberships while the actor is the helper. Policies that
compare a record with the caller (`resource.person == principal`) must then compare with the person, and only for reading.
It is one more way to build a session's principal and it needs its own mutations.

## Risks

- **Pressure.** A person may accept because staff asked. Hence a plain text, refusing without a reason, and a limit on
  repeated requests, refused or not answered.
- **Children.** A minor's yes is weak. So a minor's account is never opened (decision 4). An account whose age is not known counts as a minor's.
- **A shared screen does most of this** with no new door into the data. If calls are rare, that may be enough.

## Built so far

**Requests and answers** (`crates/kernel/src/assisted/mod.rs`, `crates/server/src/assisted.rs`).

- `POST /v1/assisted-access` asks, `GET` lists the caller's own requests and those about them, and `{id}/accept`,
  `{id}/refuse` and `{id}/end` answer and end. All are refused to someone acting for another person.
- The tenant names the roles (`assisted.roles`). By default only its administrators ask: `tenant_admin` in the list is an
  admin role over the whole tenant, so a coordinator of one site is not one. An empty list: nobody asks. One membership in such a role must reach the person
  wholly, as for a delegation: every membership and every record naming them.
- A person is an adult when every record the pack keeps a birth date in (`assisted.birth_dates`) shows one older than
  `assisted.adult_age` (18, may only be raised) and there is at least one. On the birthday itself it is still no.
- A role a member has lost with their record (suspended, archived: `access.person_status`) asks nothing and gets no yes,
  though the membership is still there.
- Whoever made the last change to the birth date of a record that names the person gets the same no, also when they changed
  it before the record named anyone, until someone else has changed that date; linking or unlinking the record clears
  nothing. So does whoever took a dated record off the person. Each change leaves an audit row (`assisted.birth_date`,
  `assisted.record_off`) without the date.
- A minor, an unknown age, a tenant-wide admin, a higher role, someone out of reach and an unknown id get one answer,
  `assisted.not_possible`, so asking tells nothing. All of it is asked again when the person says yes.
- A request waits `assisted.answer_minutes` (60). One may be open at a time between the same two people, and after a
  refusal the same member waits `assisted.pause_after_refusal_hours` (24). After `assisted.max_unanswered` (3) requests
  taken back or left without an answer within that time, they wait too (`assisted.asked_often`). A look lasts what was asked for, at most
  `assisted.max_minutes` (30, a tenant may shorten it).
- The database holds it too: only the person asked answers, never longer than asked, and what was asked never changes.
- Each step leaves an audit row naming both. Nobody is notified yet: the person sees the request on their own page.

**The look** (`crates/kernel/src/assisted/view.rs`).

- `GET /v1/assisted-access/{id}/records/{entity}` and `.../{record}` read records as the person sees them, with the filters,
  search, sort and pages of `/v1/records`. Every request asks anew whether the yes is live, the rules still hold and the person's own
  access is open, before its audit row and again where it reads; whatever is missing gives one answer, `assisted.no_look`.
- The policies are asked with the person's memberships and as the person, for one read in a read-only transaction. No token of
  theirs is made, and the log names the member who looks.
- A look shows less than the person sees: only the tables the pack lists (`assisted.tables`), and never the fields only the
  person themself, a guardian or the staff in charge read (contacts, birth date, notes). Nor what a record shows to one
  reader by name, such as a phone number a tutor shares with the family of a pair. Nor a field the
  agency added (ADR 038), whoever may read it. This took the place of a new mark in the
  blueprint: what a pack does not list stays closed, a name shown through a reference included.
- An agency's screen settings (ADR 030) hide a field on a screen, not in the records: a look shows it as `/v1/records` does.
- The audit row (the path, never the filters) is committed before the read. Both people read the list of looks at
  `GET .../{id}/reads`.
- Not there yet: the page layout as the person gets it (`/v1/screens`), a notice sent to the person, and the screens.

## Tests the whole needs

Without a yes nothing opens; the asker, a guardian and an admin cannot give it; it closes at its end, when either side
ends it and when a membership goes; no write passes, whatever the policies say; an administrator's account, a minor's and one
outside the helper's reach are refused; the inbox and private fields stay hidden; each read has its row, naming both; a
second person's data never appears. Each refusal with its mutation.

## Decisions (22 Dec 2026)

1. Read-only access with the person's own yes is accepted.
2. Reading only: staff never fill in forms or act in the person's name.
3. Only the roles a tenant names may ask; its administrators alone by default (owner, 26 Dec 2026; before: none).
4. A minor's account is never opened, not even with a guardian's yes.

Size: about the size of support access, in two branches (requests and answers; the view and its
session), plus the screens.
