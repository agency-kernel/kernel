# 032. Onboarding steps: declared per audience, status derived, done only by the right person

- **Status:** proposed (lane K-MOD, f-onboarding-steps)
- **Date:** 2026-12-21

## Context

Parents and tutors onboard through ordered steps (the journeys the agencies run today: a parent's, a remote tutor's
and an in-person tutor's): fill in a profile, check a second contact, book an information or welcome meeting,
accept the rules, give school wishes, then documents and a signed contract (next row) and a team validation. Each
step can be locked until others are done, and the person's dossier has one status computed from the steps with a
precedence (feature-gaps 17: "derived lifecycle with precedence, disjoint statuses", AWKWARD today). The pack
already stores each done step as the date it was done on the person's record (`info_meeting_on`,
`rules_accepted_on`, ...), so no flag can disagree with a date; what is missing is the order, the locks, who may do
a step, and the dossier status.

## Decision

A module `onboarding` (crate `mod-onboarding`, on `kernel-api` ports only, like `mod-matching`) and a pack file
`packs/<pack>/onboarding.yaml` (format `onboarding/1`, loaded and checked by `manifest`). The module names nothing
of the pack.

- **Journeys.** A journey is declared per audience: the subject entity (the person record), a CEL condition on it
  that says who the journey is for (`kind == 'tutor' && 'remote' in modes`), and its ordered steps.
- **Steps.** Each step has an id, a label, the subject's date field that records it done (`done: info_meeting_on`),
  the steps it is locked until (`after: [profile]`), who does it (`by: subject`, `staff` or both; an acceptance is
  `subject` only, feature-gaps 19), its kind and the subject fields it writes:
  - `form`: the listed subject fields, checked by the blueprint's own rules; never a step's date, of any journey
    on the subject (a form would otherwise complete a review or record a consent for someone else);
  - `accept`: nothing but the date (rules, charter);
  - `meeting`: a booking on an existing session of a declared kind (a participation written by the scheduling
    module's `booking.rs` as the declared principal `booking`: nobody gains a right on a meeting, and a booker never
    reads who else is booked); the date is the session's day, set when staff confirm that the booker came, with
    their own rights, never by the booking itself. Taken back, the date falls to the booker's latest other meeting,
    and one this meeting did not give stays;
  - `review`: a staff check of the dossier, nothing but the date (`by: staff` only);
  - `wishes`: up to `max` ranked references (school wishes of an in-person tutor), stored on the subject;
  - `contact_check`: done by the identity lane's code check (f-self-signup); declared now, run when it lands.
  A step is done through one module route that runs the subject blueprint's module-only command `onboarding_step`
  with the step's fields and date in one unit of work; the generic edges cannot set a step date alone.
  The route is `POST /v1/onboarding/{id}/steps/{step}`, answering the new dossier like the read; the day is the
  tenant's, never one the client sends (an acceptance is not backdated). Part 2a does the steps that write nothing
  but their date (`accept`, `review`); `form` and `wishes` come next, `meeting` with the scheduling module and
  `contact_check` with the identity lane.
- **Status, derived on read.** A step is `completed` (its date set), else `locked` (a step in `after` not done), else
  `available`. The dossier status is the first of the journey's ordered rules that holds, CEL over `steps` (a map of
  step id to done) and the subject (`pre_registered`, `to_validate`, `active`, ...): the precedence is the order,
  and the statuses are disjoint by construction. Read through the caller's view: a person the caller cannot see is
  `record.not_found`, like any record; a field the view leaves out reads as unset, so a `when` or a rule over it does
  not hold.
  The read is `GET /v1/onboarding/{id}` (the subject's id): `{journey, label, status, status_label, steps: [{id,
  state, done_on, by, kind, label}]}`, the labels in `?locale=` with the tenant's overrides, as `/v1/meta` gives an
  entity's (a client shows them and names nothing of the pack). Its entry in `crates/server/routes.yaml` names the module (`module: onboarding`), since the module owns
  no entity: the route is hidden when the module is off, as a module's own routes are.
- **Who.** Every read and write is the caller's own: Cedar decides who sees and edits the subject; the module adds
  the step's `by` (the subject is the caller's own person record, through its actor; staff is anyone else the
  kernel lets edit it) and the lock order. Personal acceptances are never done by staff, and nobody reviews their
  own record, nor that of whom they act for: acting for a colleague does not make a person someone else.
  A person's own acceptance runs the command as them, and they may not `edit` their own record. The blueprint
  names the field in `access.self_update.module_fields`. A module-only command that sets only the row's own
  person's self-edit fields, the person acting as themself, then runs under the self edit's grant
  (`update_residual`, as a plain self edit), judged on the fields the call sets: the acceptance alone. A staff
  date in the same call, a guardian for their child or as themself, someone acting for the person, and any
  command that is not module-only still need `edit`. At load a module field is in a module-only command's fields,
  in no ordinary command's and in no create, update or edge list, under `self_update`'s other limits. So no generic create, update,
  command route, bulk command, import or replayed command takes it, from the person either. Refused: putting the
  date on the generic update with an edge list (any self edit could then set it out of order), and a module write
  as the system (the caller's Cedar would no longer decide).
- **Several people at once (G-PCW-53).** `POST /v1/onboarding/steps/{step}` with `ids` does the step for each
  person through the single step's own path, each on its own and in the order sent, with its outcome: an already
  done step, a locked one, one's own review or that of whom one acts for, and a hidden person (as an unknown one)
  are refused as the single step refuses them, and keep none of the others back. Refused as a whole with no person
  or more than `onboarding.step_max_people` (declared, at most 200). Refused: running `onboarding_step` as a kernel
  bulk job, whose items would run the command without the module's order and `by`.
- **Profile checks at hand-in (#120).** A pack may declare `hand_in:` in onboarding.yaml: the journeys whose
  acceptance (the person's hand-in) and review (the staff's approval) check rows across records before the step
  is written, the subject's fields (pupils wanted, chosen programmes, teaching modes with their remote and
  in-person values), the weekly-window entity (owner and programme fields, the kind value that means offered and
  the current state) and, if in-person slots keep hours, two int settings for them. Both steps call one function: the distinct
  weekly slots (weekday, start, end) the person offers must be at least the pupils wanted, and each slot lies in
  one window of a chosen programme (remote; a chosen programme with no window sets no limit) or within the
  in-person hours (in person); either is enough for both modes. The rows are read as the flow principal, through a
  view-only pack policy: a person reads no programme's windows and a reviewer may not read every slot, so the
  answer must not depend on who asks. The step itself is still the caller's own, and a refusal names a slot only
  when the caller can read it. A slot counts from the day it is offered, even one whose `valid_from` is still ahead: the tutor offers it, and
  only an ended slot (`valid_until` past) is no longer offered. Nothing is checked on a save or on a later edit of
  a slot.

## Alternatives considered

- A blueprint lifecycle for the dossier: transitions cannot express "computed from several dates with
  precedence"; a stored status could disagree with the dates.
- Kernel `derived:` rules: they recompute a stored state at instants; a dossier changes on writes, not times, and
  the steps' order and `by` are a module's rules, not the kernel's.

## Consequences

- A new journey or step is pack YAML; the module and kernel do not change.
- The status is computed on read, so a list cannot filter on it in SQL yet; the pack keeps its computed columns
  (`onboarding_steps`, `onboarding_done`) for lists until a stored copy is needed.

## How it is enforced or revisited

In two parts. Part 1 (journeys loaded and checked, the dossier read): `onboarding_refusals_at_load` in
`crates/manifest/src/tests.rs`, `crates/mod-onboarding/src/tests.rs` and `crates/server/tests/onboarding.rs`
(`a_dossier_follows_the_journey_of_the_person`, `a_hidden_person_reads_like_an_unknown_one`), mutations in
`tests/mutations.d/kmod-onboarding.yaml`. Part 2 (doing a step, the `by` rules and locks on writes):
`crates/server/tests/onboarding.rs`: a step done out of order is refused; an acceptance by staff is refused; a person
the caller cannot see answers like an unknown one; the dossier status follows the precedence. Each protection has a
mutation (`tests/mutations.d/kmod-onboarding.yaml`). Load checks in `manifest::onboarding`; the module fields: `a_self_update_module_field_is_a_module_only_commands_alone`, and the person's own acceptance: `the_step_command_takes_the_persons_own_acceptance_alone` (`crates/server/tests/people.rs`), mutations in `tests/mutations.d/kmod-self-step.yaml`.
