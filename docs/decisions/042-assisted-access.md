# 042. Assisted access: a member of staff sees a person's view, with that person's own yes

- **Status:** proposed
- **Date:** 2026-12-24

## Context

Someone is stuck on their own page and calls. Staff can look at the records under their own role, or act for someone
under a delegation (ADR 004); neither shows what the person sees. Signing in as the person, or making a token of
theirs, would answer it and would also let staff act in their name. This is tier 1 (identity, access).

## Decision

1. **The person says yes, on their own sign-in.** A request holds who asks, why and for how long. Nobody answers for
   someone else: not a guardian, a delegate, the helper or an administrator. No answer lapses.
2. **Reading only.** Staff never fill in a form or act in the person's name. The session is read-only in its
   transaction and at the one point every policy answer passes, as for a support grant (ADR 029).
3. **Only the roles a tenant names may ask** (`assisted.roles`); by default its administrators alone,
   those of the whole tenant. A tenant adds roles, or empties the list and nobody asks. One membership in such a role must
   reach the person wholly. A tenant-wide administrator's account and a role above the helper's are never opened.
4. **Never a minor's account,** not even with a guardian's yes. An unknown age counts as a minor's. Who
   last changed a birth date of the person cannot open the account: staff who may edit a record do not make an adult of
   a minor to look.
5. **The helper stays the actor.** Policies are asked with the person's memberships and as the person, for that one
   read; no token of the person is made, and every log row names both.
6. **Less than the person sees.** Only the tables the pack lists (`assisted.tables`), and never the fields only the
   person, a guardian or the staff in charge read.
7. **Short, and ended by either side.** At most 30 minutes (`assisted.max_minutes`, a tenant may shorten it). Every
   request asks again whether the yes is live and the rules still hold.
8. **Logged before it is read,** and both people can read the list of looks.
9. **A refusal tells nothing.** A minor, an unknown age, an administrator, a higher role, someone out of reach and an
   unknown id get one answer.

The details and what is built so far are in [assisted-access.md](../assisted-access.md).

## Alternatives

- **Sign in as the person** (impersonation): staff could sign, consent or send in their name, and the log would name
  the wrong actor.
- **One table with support grants,** told apart by a kind: a mistake in one would open the other. Who answers and
  whose view it is both differ.
- **A guardian's yes for a minor:** refused for now; a call with a shared screen covers it with no new door.
- **A shared screen only:** no new door at all, but nothing holds what is shown or records it.

## Consequences

- It is one more way to build a session's principal, so a change to the session or to a policy that compares a record
  with the caller must keep the look's tests.
- A pack that lists no tables shows nothing, and a tenant that empties `assisted.roles` has the feature off.
- Ages are what the records say. Not caught: a wrong date given when a record is created, an existing adult's record
  linked to a pupil who has no dated record, a date changed before this was built, and two members of staff acting
  together. The audit log names who changed a date since.
- In an agency with one member of staff, a date they corrected themself keeps that account closed to them.
- Nobody is notified of a request yet: the person sees it on their own page.

## Enforcement

`tests::assisted` in the kernel and `crates/server/tests/assisted.rs` over HTTP; each refusal has its mutation in
`tests/mutations.d/bop.yaml`. The database refuses an answer that is not the person's and a window longer than asked.
