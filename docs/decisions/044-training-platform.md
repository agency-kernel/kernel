# 044. Training platform: enrolled out, completed in, one step unlocked once

- **Status:** proposed
- **Date:** 2026-12-25

## Context

Some agencies train their tutors on an outside platform before the first session. Today staff create the account there,
watch for the certificate and tick it off by hand. An agency wants the enrolment to go out by itself, the completion to
come back and unlock the next sign-up step, and a certificate uploaded by hand to do the same when there is no platform.
Four parts: (1) the port, the gate, the settings and a simulator; (2) the queue that enrols; (3) the completion message
and the step; (4) the certificate by hand, and the reminders. A real platform comes after all four.

## Decision

1. **A port of two calls.** `kernel_api::training::Training`: `enrol(person)` and `withdraw(key)`, both safe to repeat.
   What comes back is not a call: it is one signed message, `training.completed`, through the entry of k-inbound-signed.
2. **The least that works.** The first name, the last name and the email address the platform writes to. No birth date, phone,
   site or notes, and no setting adds one.
3. **A key that names no one.** The platform knows a person by a random id made for this enrolment, never the record's.
4. **Who, in the pack.** `packs/<pack>/training.yaml` names the entity, who is trained, who has left, and the field whose
   options each get a group (how a tutor teaches). A pack without the file enrols nobody.
5. **What, in the settings.** `training.enrol` (off) and `training.groups` (`mode=group`, the platform's own id). A person
   with two modes joins both groups and leaves the agency's others; a group the settings do not name is never touched. A
   mode without a group enrols nobody: a platform account without a course would only confuse. A person enrolled before, who moves to such a mode, is refused the same way, and the queue
   removes them.
6. **One gate.** `adapter-training` holds the only way to a platform. A person leaves only while `training.enrol` is on and
   the `training` connection is proven (ADR 037), read again after the key. A removal needs the connection alone.
7. **The queue (part 2).** `training_people` has one row per person enrolled or to enrol, written by `kernel::training`; its
   id is the key of point 3. A person is looked at again every `training.check_hours` (24): enrolled again, which changes
   nothing when all is as it was, so no hash or list of changes is kept. The row is marked before the call, so a person
   whose enrolment was never answered is still removed. A row given up is tried again a check later, for ever: a removal
   is never lost. The row says why a person is not enrolled (`training.no_email`, `training.no_group`).
8. **Not the people already taken on.** The pack names the date that says the team has validated someone (`settled`).
   Switching enrolment on does not write to them, unless `training.enrol_settled` is on. Someone validated after they
   were enrolled keeps their place.
9. **Done is a date (part 3).** The person has a date of their own for it (`done` in `training.yaml`), written only by the
   module-only command the signed message runs (`training.completed`, the key of point 3 and the time). It is set in the
   transaction that records the message, so the same message counts once; a later one for a person who is done already
   changes nothing. A completion for a key this agency does not know is refused (`training.unknown_person`). Whoever is
   done keeps their place on the platform and is not enrolled again.
   **The steps that wait** are a setting, `training.steps` (`journey/step`, none by default): the dossier shows them locked,
   with `needs_training`, and the step route refuses them, until the date is set. Only the people the pack trains wait, and
   a step done before stays done.
10. **By hand, the same field (part 4).** The certificate is a file of the person's record (ADR 031), private to the
   staff; `training.yaml` names it. Staff check it and record the training (`POST /v1/onboarding/{id}/training`), which
   runs the command of point 9 as them. A file alone opens nothing, nobody records their own, not even acting for a
   colleague, and it happens once, whichever way comes first. It needs no platform at all. Handing in the file by the
   person themself waits for the apps to upload files.
11. **Reminders (part 5).** `training.remind_days` after the enrolment, and after each reminder, whoever has not finished is
   reminded, `training.remind_times` in all; 0 days, the default, reminds nobody. The queue only notes the day on the
   person's record (`since`, `reminded`, `reminders` in `training.yaml`, through a command of the timer's own), and the
   pack's automation `training_reminder` sends the message when the day changes: its words, its pause and its language
   are those of any other message, and staff see on the record who was reminded, and when. Noted before the row of
   the queue is given back, so a round cut short reminds once.
12. **No value in a log or an error.** The gate answers a declared code, never the platform's words. `Trainee` prints its
   key and modes.

## Consequences

- Two modes cannot name the same group: a pairs setting takes each name once. The learning content (ADR 043) brings the
  option that allows it; the groups take it once both are in.
- An agency that moves to another platform account enrols everyone again there; the old account is emptied by the agency.
- A real platform is one more `Service` and its declaration. It says "tested on a simulator" until a real run.

## Rejected

- **A nightly round with a hash per person**, as for the CRM. The CRM gets a list of fields the agency picks, which may cost
  a call each; here one repeated call says it all.
- **Polling the platform for completions.** Late, and one more key with a wider right than the platform needs to give.
- **A flag "trained" beside the date.** The two could disagree (ADR 032).
- **The agency picks which fields leave**, as for the CRM. The platform needs these three and nothing else.

## How it is enforced or revisited

`crates/server/tests/training.rs`, `crates/server/tests/training_sync.rs`,
`crates/server/tests/training_step.rs`, `crates/adapter-training/tests/gate.rs` and `the_training_file_names_choices_of_its_entity`;
mutations in `tests/mutations.d/adapter-training.yaml`. Revisit when a platform cannot take a key of ours.
