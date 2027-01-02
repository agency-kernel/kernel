# 054. The stage of a person: worked out from their records, and stored

- **Status:** proposed (lane K-PPL, k-person-status part 3)
- **Date:** 2026-12-28, numbered 2027-01-01

## Context

Staff ask one question of a person's file: where are they? Still registering, waiting for the team, waiting for their
background check, waiting for a pupil, tutoring. Today the answer is spread out:

- `status` (pre-registered, active, suspended, archived) is typed by staff, and one nightly rule moves a pupil on
  (part 2 of this row). A pupil who comes back from the archive waits as pre-registered too.
- The onboarding dossier has a status of its own (ADR 032), worked out when it is read. No list filters on it, no
  message starts from it, and it knows only the steps, not the background check, the pairs or the sessions.

Two answers can disagree, and neither follows what happens to the pairs. The order also matters: someone whose check
was refused and whose certificate is missing is told about the check first.

## Decision

1. **One stored field, written by the kernel only.** A blueprint may declare `stages:`, a text field of its own and the
   ordered cases that give it. No edge, command, import or module sets the field. It is stored so that lists filter,
   sort and count by it, automations follow it (ADR 046), and the history says when it changed.
2. **The first case that holds wins.** Cases are grouped by who they are for; the first group whose `for` holds is the
   person's, and its last case is `true`. So there is always exactly one stage.

   ```yaml
   stages:
     field: stage
     setting: person.stages
     settings: { sessions: person.sessions_to_active, checks: background_check.sessions }
     facts:
       check_holds: { entity: background_check, by: person_id, on: actor_id, where: { in_force: [true] } }
       pairs_open: { entity: engagement, by: provider_id, on: actor_id, where: { status: [active] } }
     frozen: { status: [suspended, archived] }
     groups:
       - for: "record.kind == 'tutor'"
         cases:
           - { id: registering, when: "record.rules_accepted_on == null", status: pre_registered }
           - { id: check_awaited, when: "settings.checks != 'off' && facts.check_holds == 0", status: pre_registered }
           - { id: certificate_awaited, when: "record.certificate_on == null", status: pre_registered }
           - { id: pupil_awaited, when: "facts.pairs_open == 0", status: active }
           - { id: tutoring, when: "true", status: active }
   ```

   This is the shape, not the pack's final list.
3. **A case reads the record, `facts` and `settings`.** A fact is a count of related records, with the options a count
   has today (`where`, `within`). The kernel counts all of them, not those one reader sees: a stage that depended on
   who looks could not be stored. `now` is refused at load. What time changes (a check that ends) is a write of its
   own record, and that write asks for a new look.
4. **When it is worked out.** In the same write when the person's own record changes. When a counted record is created,
   changes a field the fact reads or moves to someone else, a job looks at each person concerned again, as `rederive`
   does for a session. The load check derives those watchers from `facts`, so a pack cannot forget one. The job locks
   the person's row and then reads, so the last look always sees the last write. It writes nothing when nothing changed.
   A nightly pass, in bounded pages, settles what no write announced: a changed setting, a module turned on, an import.
5. **It drives the account, if the agency says so.** `person.stages` has three values:

   | Value | Effect |
   |---|---|
   | `off` (default) | The field stays empty. Everything is as before |
   | `shown` | The stage is worked out and shown; `status` stays the staff's |
   | `drives` | The case's `status` is written too |

   With `drives`, staff can still suspend or archive someone. They bring a frozen person back as today, by sending
   `active` or `pre_registered`; either is taken as "back", and the stage of that write decides which of the two is
   stored. For a person who is not frozen and has a group, typing one of them is refused: 422
   `person.status_follows`. The default changes nobody on upgrade.
   An agency looks at `shown` first, since a missing date on an old record would take an active person back.
6. **A frozen person is left alone.** In a `frozen` status the stage keeps its last value, and nothing is written.
   Bringing them back works the stage out in the same write; part 1 empties their exit date there.
7. **Who reads it.** The stage tells of things some readers may not see, such as a check that is missing. So the field
   has to be `internal`, and the loader refuses `stages` on one that is not. The person reads their own through the
   onboarding dossier, whose labels are written for them.
8. **What it replaces.** With `drives`, the nightly rule `pupil_becomes_active` does nothing: the pupil's cases ask the
   same number of sessions, at once instead of the next night. It keeps working for an agency without stages. The
   dossier of ADR 032 keeps its steps. Showing the stage as its status, so the two cannot disagree, is a change of the
   onboarding module and belongs to its lane.
9. **Erasing** (ADR 048): the stage is a closed word that names nobody, so it stays. An erased person is archived, so it
   is frozen as well.

## What an agency sets

`person.stages`, the number of sessions (`person.sessions_to_active`), whether a background check is asked, and the
words shown for each stage. The order is the pack's. In the terms of ADR 052, the cases are a table that opens
nothing: an editor for conditions would let one wrong line set every tutor back to pre-registered. An agency that
needs another order asks for it.

Lists and their tabs may filter by the stage like by any stored field, for the readers who see it (point 7). The tabs on
`status` stay for everyone else.

## Refused

- **Worked out on read**, like the dossier. Nothing could filter, notify or set a status from it, and a list of
  200,000 people would count four tables for each row.
- **Automations that set `status`**, one per event. The precedence would live in the order they happen to run in.
- **A lifecycle on the person with a command per step.** Every stage would need a way to every other, and an import or a
  correction would have to walk through them.

## Consequences

- Five kinds of write now queue a small job: the person's sessions, attendances, pairs, checks and memberships. An
  import of 10,000 sessions asks once per person, not once per session: the job's key is the person until it has run.
- A stage follows a counted record within seconds, not in the same transaction. The page of a new pair may show the old
  stage for a moment.
- A key with no version means a write during the job must queue another look. The job therefore frees its key before it
  reads, and a test races the two.

## Tests

One per case and per pair of neighbouring cases (both hold, the first wins), for each group; a frozen person; a return;
`off`, `shown` and `drives`; a hidden reader; a write that races the job; the nightly pass after a changed setting; and
at load: `now`, a last case that is not `true`, an unknown fact, a field that is not internal.

A mutation for each protection: the order of the cases, `frozen`, `internal` at load, the edge refusing the field, the
422 under `drives`, `shown` leaving the status alone, the tenant of a count, the lock before the read, and the key
freed before the read.
