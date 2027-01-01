# Planning module: design for the second back-office test

Status: **building** (27 Nov 2026). Step 0 done: the platform-gap work has merged and this plan is adjusted to
it (§1, §2, §5.1). Step 1 (the pack part) is on branch `feat/planning-pack`; step 3a is on main; steps 3b, 3c and 5
are in flight on their own branches.

**Goal of the test.** Rebuild the session planning module of an existing tutoring back office on this platform,
timed like the learner test: sessions and series, pairing, rooms, availability, conflicts, cancellation and moves,
attendance and reports, calendar and filters, two delivery modes, notifications. Planning is the most complex module
of that back office: it holds most of its business rules, most of its jobs and about a third of its known bugs.

**Inputs.** A private parity checklist of the existing back office (API, web back office, mobile app, QA suite):
**209 rules and edge cases** with file and line references, kept outside this repository. Below, each item is
referred to by its group and number (A1…K9) and described generically. Read with
[guards.md](guards.md), [domain-model.md](domain-model.md), [slice-1.md](slice-1.md) and ADRs 008, 018, 021–024.

## 1. Summary

| Class | Items | Meaning |
|---|---|---|
| Covered on main | 41 (20 %) | Works on main today: slice 1 series and occurrences, derived status, refusal codes, scope probes (34); the back office's list contract, CSV, row flags and drawer (+6, merged); the cancel reason (F1, step 3a) |
| Config only | 74 (35 %) | Blueprints, policies, labels, screen config, flow declarations. Most depend on a generic feature below. A new config key is a small code change: a registry entry and a consumer (ADR 024). Includes H12–H15 and H22, which became config once rich filters, reference pickers and saved views merged |
| New generic platform feature | 80 (38 %) | Platform work, done once, reusable by other packs; grouped into the steps of §5 |
| Module-specific code | 0 | None found necessary. Anything that turns out specific during the build is listed as debt (AGENTS rule 1) |
| Deliberately left out | 14 (7 %) | §7 |

Step 0 recount (27 Nov 2026), done conservatively. An item changes class only when the merged feature alone is
enough for it and that feature's tests on main show it; partly unblocked items stay where they were. Before the
recount the classes were 34 / +6 / 69 / 86 / 0 / 14.

| Gap work | On main? | Effect on this plan |
|---|---|---|
| Back office (list contract, CSV, row flags, drawer) | yes (`spikes/bo-learners`, generic records edge) | +6 covered (G27, H6, H9, H11, H19, H28) |
| `applies_when` closed vocabulary | yes (PR 6) | Step 9 needs only variants; I11–I13 and H5 still wait for lifecycle variants |
| Reference records and labels, computed columns, org units as records | yes (PR 9) | Used by step 1 (`ref:` and read-model labels on pairs, rooms, availability) |
| Rich filters and saved views (relative dates in the tenant zone, multi-value, typed operators, personal and shared views) | yes (PR 10) | H12–H15 and H22 are config; H4 (calendar default view) and H25 (renderer zone label) wait for the renderer |
| Module wiring by config | yes (PR 7, PR 17) | The planning entities belong to the `scheduling` module |
| Automations and durable jobs (job table with leases, pinned versions, two-instance test, outbox delivery) | yes (PR 2) | Step 2 shrinks to what is left, see §5.1 |
| Command inputs, guards, relations, locks, `set`, dry-run | yes (PR 1, step 3a) | Step 3a done; F1 covered |
| External packs (`AP_PACKS_PATH`) | yes (PR 18) | None for this module; a private pack can carry agency variants later |
| Public residual renderer | no, in review (PR 19) | Needed by step 4 (conflict refusals filtered through the caller's residual) and by matching (step 12) |
| Kernel UI flags | yes (row flags of the records edge) | P7 can compare flags with outcomes on generic entities |

Effort (as planned on 26 Nov, before step 0): **about 52 agent-hours of work** for full parity of the web back office and the API, plus 30–50 % for runner
queue and review rounds (**68–78 hours of wall clock with one agent**). The **timed cut** (§5.2) that can pass its own
core tests is **about 26 agent-hours** (34–39 hours of wall clock); the UI (step 14) and test (step 15) shares are the least certain, so plan for up to **30 agent-hours** (40–45 h). The first draft's 12–16 hours left out flows,
durable timers, command inputs and concurrency, which the core tests need. **Left after step 0** (27 Nov): about
**44 agent-hours** for full parity and about **18 agent-hours** for the cut, since steps 0, 1 and 3a are done, step 2
is about half done and the filter part of step 14 has merged (§5.1).

## 2. What the platform already does

**On main:**

| Area | Covered | Items |
|---|---|---|
| Recurrence | RRULE daily, weekly, every N weeks, several weekdays, monthly with `last_day` on short months, yearly, count, until | A3, A4, A7, A8 |
| Period bound | Series stop at the period end; a start after it is refused with the end date | A10, K8 |
| Edits | This / this and following / all; overrides keep their state; regeneration key (series, original start) unique; the past is fixed | A24–A27, A31, A32 |
| Unit of work | One command, one transaction; checks before the first write; timers after commit; one participation per party and occurrence | A17, B19, E6 |
| Time | UTC instants plus an IANA zone per occurrence; wall time kept over DST; device zone plays no part | E8, F16, H27, K5, K9 |
| Derived status | CEL rules over participations and the clock, materialised by timers; presence from join webhooks; the provider-late alert | G4, G6, F13 |
| Lifecycle | Transitions declare causes; trail with actor, subject and cause; 404 / 403 / 409 with reason codes; one transition table that every cascade goes through | B6, K2, K3, F5, F20 |
| Reports | One report per occurrence, drafted on entering a state of `report.opens_in` (done or beneficiary-absent by default) for the kinds of `report.opens_for`; `subject_only` sign. A held lesson also opens its pupil's feedback, one draft (`feedback.opens_for`) | G29 |
| Access | Provider and beneficiary scoping; acting for a child; deny by default; hand-written same-tenant scope probes | I2, I7, I8, I9 |
| Ops | No business switches in the environment; channel capture outside production | J13 |

**Merged since (step 0, 27 Nov):** the generic records list with search, filters, sort, offset and total (G27 row
flags from the API, H6 cards toggle, H9 drawer with deep link, H11 search, H19 CSV export, H28 status filtered and
paged in the query with unknown values refused); rich filters and saved views; reference records and labels;
`applies_when`; module wiring; automations on a durable job table with the transactional outbox; command inputs,
guards, locks, relations, `set` and dry-run (step 3a, see the note under §5.1).

Not on main: the derived-status timers of `mod-occurrences` still use the in-process adapter (moving them onto the
job table needs a module job kind, `docs/automations.md` open points); there is no version check on writes (step 3c,
in flight); automations have no pause or shadow mode. Matching (ADR 022) is decided but not built: spike S5 measured
only the scoring hook.

## 3. Generic features the module needs

Each feature is generic: it is described without the tutoring pack and has to serve home care and training as well.
"Gap work" marks a feature the learner test already listed as a platform gap (B13–B17 and its long tail). It may land
with the current platform-gap work; step 0 checks what has landed and shrinks the matching step.

### 3.1 Top 10 (by items unlocked)

| # | Feature | Unlocks | Why it is generic |
|---|---|---|---|
| 1 | **Durable flows and timers on Postgres** (§5.3): an event on a record triggers commands and notifications; recipients declared relative to the record (guardian, manager, participants by role, cc rules); exactly once per (flow step, recipient, channel); idempotent replay; timers fire once with several instances | B2, J1–J9, J12, J14, F14, F18, G18, G22, G28, K6 (≈ 22) | Every pack sends "created", "moved", "cancelled", reminder messages; GM1, GM2, GM7, GO4 |
| 2 | **Command inputs and guards**: a command declares several input fields with field rules and conditional rules (detail required when the reason is "other"), and CEL guards over the record, the inputs and the clock (start still in the future); refused with the command's reason code | A33, F1, F8, F10, G2, B5 (≈ 8) | Today `CommandDecl` has no inputs and no guards; every cancel, move and dissociate needs both |
| 3 | **Declared conflict rules and resources**: an entity declares overlap rules over its participant roles and its resource (room); the kernel checks them in the unit of work for every writer (create, edit, bulk, group edit, flows); the refusal lists only the conflicting records the caller may see (GA17); self and the same command's set excluded; adjacent slots allowed; Resource entity with capacity and a severity (block or warn) | C1–C5, E1–E5, D2 (≈ 15) | Shifts, visits and classes all double-book people and rooms; GD15 |
| 4 | **Cross-record guards**: CEL guards and record rules may read referenced records (the report's state, the site's attributes) and are enforced for every writer; field guards by state or by record value (locked fields) | A2, A34, A37, G3, G17 (≈ 8) | GD15; "locked once validated" is universal |
| 5 | **Occurrence parent/child**: a parent occurrence per slot with one child per provider; parent status derived from children; cascade rules on cancel and edit; nested rows in lists | A22, A23, F6, F11, H20, C4 (≈ 8) | Domain model §8; whole-class sessions, team visits, multi-trainer classes |
| 6 | **Matching module** (ADR 022): candidate query from CEL constraints compiled to SQL under the access filter; pack scoring; proposals with reasons; capacity ledger; group drafts not saved until confirmed | B9–B14, B18, B20, B22 (≈ 10) | Already an accepted ADR |
| 7 | **Availability**: one entity of recurring windows with exceptions and a zone, interval operations in CEL (`covers`, `overlaps`), "taken vs free" query against bookings | B12, B15, D1–D3 (≈ 6) | Domain model "Availability"; every agency plans against it |
| 8 | **Lifecycle variants and `applies_when`** (gap work for `applies_when`): one entity, several lifecycles chosen by fields fixed at creation (type, mode); one closed targeting vocabulary for screens, labels and rules | G7, G8, K4, I11–I13, H5 (≈ 10) | ADR 018 variants; H10; GD18 forbids copies per mode |
| 9 | **Calendar block** (web first, native later): month, week, day and agenda; several sources (occurrences, closed days, other entities); fetch window per view; read-only items opening the detail; user's default view | H1–H4, H24 (≈ 6) | Every agency has a calendar; no per-module calendar |
| 10 | **Org-unit calendars, org-unit config scope and booking rules**: closed days per org unit inherited down the tree, a closed-day policy per series (skip or allow), config resolved at org-unit scope (ADR 011 level, not built), so a retroactive window per site floored at the period start | A11–A16 (≈ 7) | Domain model "Calendar" and "BookingRule" |

### 3.2 The rest

| Feature | Items | Step |
|---|---|---|
| Optimistic concurrency: every mutable record has a version; a stale write is refused with `record.stale` | A36 | 3c |
| Command dry-run: same checks, no write; serves the recurrence preview, conflict pre-checks and live form warnings | A20, E7, E9 | 5 |
| Bulk commands with per-item outcome, and a job entity with status and progress on the durable job table | A18, A19 | 6 |
| Series additions: RRULE sets (several rules, RDATE) for A/B weeks and explicit date lists; horizon from referenced dated records (provider commitment end) with an extension flow; series roster template | A5, A6, A9, A28–A30, D5 | 7 |
| Cascade rules on relationship end and on cancel (what happens to future occurrences, pairings, unstarted reports, capacity, access) | B5, F4 | 8 |
| Derived status over related records, and derived instants with offsets (start minus join window, end plus overrun grace) | B4, G5, G10, K1 | 9 |
| Windowed threshold rules over a record's history ("2 in a row", "3 of the last 8"), once per crossing, re-armed (ADR 008 rolling counters) | F19 | 2 |
| Inbox items (typed, dedupe key, read state, deep link or informative) | J10 | 2 |
| Participant eligibility rules per participant role (a mode needs a matching role; who may register) | B23, B24 | 10 |
| Occurrence capacity and self-registration (bookable occurrences, rebooking cancels the previous booking) | B25, C6 | 11 |
| Occurrences reference engagement fields; relationship end kinds | B7, B8 | 10 |
| Report sections per participant; child tables in blueprints (per-beneficiary scoring) | G13, G19 | 13 |
| History block: trail entries of a record (before/after, actor, reason) in a detail tab | F12, H7 | 14 |
| Rich filters (gap work): date range and period chips, multi-value, current period by default; reference pickers and labels in lists, filters and search; user-level preferences; renderer zone label | H12–H15, H22, H4, H25 | 14 |
| Kernel-driven UI flags (gap work) and native records blocks (gap work) | I6, H21 | 14 / §7 |

## 4. Remaining items by class

Config items need no new generic code once the features above exist (a new config key still needs its registry entry
and consumer). The reason is given where the class is not obvious.

| Group | Config only | Generic (feature) | Why the generic ones are not config |
|---|---|---|---|
| A. Creation, recurrence (40) | A1, A21, A35, A38, A40 | A2, A5, A6, A9, A11–A16, A18–A20, A22, A23, A28–A30, A33, A34, A36, A37 | Series sets, calendars, org-unit config scope, bulk, dry-run, command guards, cross-record guards, versions |
| B. Pairing, matching (27) | B1, B3, B11, B13, B14, B16, B17, B21, B22, B26, B27 | B2, B4, B5, B7–B10, B12, B15, B18, B20, B23–B25 | No matching, availability, flows, eligibility or cascades in the kernel yet |
| C. Rooms, capacity (11) | C7, C8 | C1–C6 | No Resource or conflict rule yet |
| D. Availability (5) | — | D1–D3, D5 | No Availability entity yet |
| E. Conflicts (10) | E2–E4, E10 | E1, E5, E7, E9 | Same conflict feature; live warnings need dry-run |
| F. Cancel, move (21) | F2, F7, F9, F14, F15, F18, F21 | F1, F4, F6, F8, F10–F12, F19 | Command inputs and guards (reason, start in the future), cascades, history block, thresholds |
| G. Attendance, reports (29) | G1, G8, G11, G12, G14–G16, G18, G20–G23, G25, G28 | G2, G3, G5, G7, G10, G13, G17, G19 | Conditional inputs, guards on the related report and the clock, variants, derived over related, report sections, child tables |
| H. Calendar, filters (28) | H7, H8, H10, H16, H17, H23 | H1–H5, H12–H15, H20–H22, H24, H25 | Calendar block, filters, references, native blocks |
| I. Roles, modes (15) | I1, I3–I5, I10, I12–I15 | I6, I11 | UI flags from the kernel; `applies_when` |
| J. Notifications (14) | J1–J9, J14 | J10, J12 | Inbox; exactly-once ledger |
| K. Lifecycle, jobs (9) | K1 | K4, K6 | Variants, durable timers |

Behaviour decided differently from the reference, on purpose (each one is a guard):
- Cancel is allowed while under way (slice 1); the reference allows it from planned only. The pack's `from` list decides (F2).
- Staff moves go through the same move command as provider moves, with a reason, history and notifications (F15).
- One holiday rule for single sessions and series; one conflict rule for every writer, bulk and group edits included
  (A12, C3, E3).
- Every derived lifecycle variant finalises by timers; none is left to manual closing (G9).
- An unknown filter value is a 400 with a reason code, not ignored (H28).
- A conflict refusal never reveals a record the caller may not see: hidden conflicts are only counted (GA17).

## 5. Build plan

### 5.1 Ordered steps (full parity)

Estimates are agent-hours of work, without runner queue or review rounds. Each step ends with its tests green and its
lessons rows (AGENTS rules 3 and 4). Flows and durable timers come first because conflicts are enforced for every
writer, flows included, and the extension, cascade and notification steps are flows.

| Step | Content | Features | Estimate | Cut |
|---|---|---|---|---|
| 0 | Check which gap-work features landed (back-office branch, `applies_when`, references, rich filters, kernel UI flags, org units as records) and the state of the outbox branch; adjust this plan | — | 0.5 h, **done** | yes |
| 1 | Pack: engagement (pair), resource (room), availability, service type reference with behaviour flags, attendance and reason fields on participation, report fields, labels, policies for seven role families; registry entries and consumers for new keys | config | 1.5 h, **built** (branch `feat/planning-pack`) | yes |
| 2 | Durable flows and timers on Postgres (§5.3): timer and job table with leases, flow declarations with pinned versions, idempotency keys, outbox delivery, inbox items, exactly-once send ledger, rolling counters for threshold rules; two-instance test | §3.1 #1 | 6 h; **about 3 h left**: the job table, leases, pinned versions, idempotent planning, outbox delivery and the two-instance test merged with automations. Left: derived-status timers on the job table (a module job kind), inbox items, rolling counters, pause and shadow mode | yes |
| 3a | Command inputs and guards: declared input fields with field rules and conditional rules; CEL guards over record, inputs and clock; refusal codes | §3.1 #2 | 2.5 h, **done** (on main) | yes |
| 3b | Cross-record guards, record rules (end after start), field guards by state and value, enforced for every writer | §3.1 #4 | 2.5 h | yes |
| 3c | Optimistic concurrency (`record.stale`) | §3.2 | 1 h | yes |
| 4 | Declared conflict rules and Resource capacity in the unit of work for every writer; refusal params filtered through the caller's access residual; severity | §3.1 #3 | 3.5 h | yes |
| 5 | Command dry-run; preview route; live form validation in the renderer | §3.2 | 2 h | yes |
| 6 | Bulk commands with per-item outcome; job entity and status route on the job table | §3.2 | 2 h, **built** (branch `feat/bulk-commands`, docs/automations.md "Bulk commands") | |
| 7 | Series: RRULE sets, org-unit calendars and closed-day policy, org-unit config scope with the retroactive window, horizon from commitment end with the extension flow, roster template | §3.1 #10, §3.2 | 4.5 h | |
| 8 | Occurrence parent/child, nested rows, cascade rules on cancel, end and edit | §3.1 #5, §3.2 | 3 h | |
| 9 | Lifecycle variants (tutoring remote, meeting, field event, in-person tutoring), `applies_when` if not landed; derived over related records; derived instants with offsets | §3.1 #8, §3.2 | 3 h | |
| 10 | Commands as config: cancel with reasons, provider move (this occurrence only, reason, idempotent replay), dissociate with cascade, one-off in a pair, manager change with end kinds; participant eligibility rules | config + §3.2 | 2.5 h | cancel and move only, 1 h |
| 11 | Occurrence capacity and self-registration | §3.2 | 2 h | |
| 12 | Matching module and availability: candidate query, constraints, scoring, proposals, capacity ledger, group draft (auto-assignment) | §3.1 #6, #7 | 5 h, **built** (branch `feat/matching`, see the note below) | |
| 13 | Reports: sections per participant, child tables, validation and correction, reminders, daily site staff report | §3.2 | 3 h, **built** (branch `feat/reports`) | |
| 14 | UI: calendar block (web), history block, filters (rich filters merged: about 0.5 h less), two agency configs (in-person agency with groups and rooms; remote agency with pairs), both modes in one tenant through `applies_when` | §3.1 #9 | 4 h | list, filters, detail, history, cancel and move dialogs, calendar month and week, 3 h |
| 15 | Seeded scenarios through real commands (series with a room, group with two providers, pair with a series at a remote agency, overlapping provider and beneficiary at two sites, family with two children); hand-listed scope probes; mutation runs; acceptance tests and screenshots (§6); parity review | — | 3.5 h | core tests only, 2.5 h |
| | **Total work** | | **≈ 52 h** | **≈ 26 h** |
| | With runner queue and review rounds (+30–50 %, as measured in the learner test) | | **68–78 h** | **34–39 h** |

**Step 1 status (built, branch `feat/planning-pack`).** Config only, in `packs/tutoring`, served by the generic
records edge and owned by the `scheduling` module: `service_type` (behaviour flags `needs_report`, `counts_in_kpis`,
`sends_reminders`, `allows_group`, `needs_classroom`, GD8), `classroom` (the room: site, capacity, conflict severity),
`engagement` (the pair: site, service type, mode, provider, beneficiary, referent, commitment end; pause, resume and
`end_pair` with a required end kind and a detail for "other"), `availability` (weekly windows and exceptions in a
zone); on occurrences the pair, classroom, service type and delivery mode; attendance, absence reason and note on
participations; typed summary, progress, homework and next steps on reports; labels; policies for seven role
families (manager, coordinator, remote coordinator, referent, tutor, parent, learner). The entity names avoid words
the platform's code uses (`resource` is a Cedar keyword, `room` the video adapter's, `end` SQL's; fitness H1). Test
`crates/server/tests/planning.rs` holds the hand-listed probes for these entities (each role's positive case, then
404 outside the view on read and on every command, 403 for visible-but-not-permitted, deny by default on create,
remote versus in-person sessions). No new config key was needed.

How popular each weekly slot of a programme is (`GET /v1/programmes/{id}/slot-popularity`, crate module `popularity`):
a rate from 1 (least) to 4 (most) for tutors and one for pupils, by how many of the programme's own people declared
themselves free at exactly that day, start and end. Worked out on read from the reader's own lists, for the roles
`programme.popularity_roles` lists: nothing is stored, and two readers of different reach may read different rates.
Assumptions, to confirm: windows with equal counts share the highest rate of the places they take; a side nobody is
counted on has no rate.

Who works with whom in an in-person group session (`/v1/occurrences/{id}/assignment`, crate module `assignment`): a
group session (a kind of `series.group_kinds`) has one part per tutor, its child sessions. `GET` proposes which pupil
goes to which part and why, and writes nothing. The rules of `assignment.rules` run in the agency's order: the pupil's
own tutor (`usual_pair`, a live pair), the tutor they had at least `assignment.frequent_sessions` sessions with, most
first (`frequent_pair`: sessions in `assignment.held_states`, absences left out), then the tutor with the fewest pupils
(`even_load`). No tutor is proposed more than `assignment.pupils_max` pupils; whoever is left is listed in `left`.
A session counts for its substitute when it had one, today's part too, and a group session itself counts for nobody:
its parts say who worked with whom. A cancelled part's pupils are pupils of the group still, so they are proposed to
another tutor or listed in `left`. A part whose report is signed or accepted keeps its pupils and gets no other.
`PUT` saves staff's own split, past that number too, in one unit of work on the version they were shown. The pupil a
part was planned for stays in it, a part not named keeps its pupils, and a pupil taken out of a part and put in no
other stays on the group session. Whoever may change the group session and sees all of its parts may ask and save.

What step 1 does not do yet. The new fields on occurrences (`delivery_mode`, `engagement_id`, `classroom_id`,
`service_type_id`) are columns and access attributes only: the session routes of `mod-occurrences` do not write
them, so every session is in person until they do, and the remote-session probes seed theirs as the database owner.
The attendance fields on participations and the typed report fields have no create or update path either
(participations and reports are not on the generic edge and declare no `create` or `update`): step 10 adds the
write paths with the commands that set them. A pair's `notes` are read by everyone who may view the pair, parents
and learners included, because there is no field-level read rule; the field is labelled as shared, and staff-only
notes wait for field-level hiding (gap below). Gaps found, each for its own branch (not built here,
details in `docs/lessons.d/planning-pack.md`): a principal has no home org unit, so tutors and parents have no org
reach and cannot reference their own site (tutors' availability is kept by coordinators until then); field rules
have no numeric bounds (capacity, minutes of the day); record rules (end after start, a reason required for an
absence) wait for step 3b; people fields (`provider_id`, `party_id`) cannot be `ref` because no party record exists
(GT7); the behaviour flags have no consumer until steps 2, 4, 8 and 13 read them; fields cannot be hidden from
some of the roles that may view a record (field-level read rules), so a pair has no staff-only notes.

**Step 3a status (built, branch `feat/command-inputs-guards`).** A command declares `inputs` (blueprint field
types, `required`, `required_when` in CEL over the inputs, `min`/`max`, `options` with labels, `format`), `guards`
(CEL over `record`, `inputs`, `related`, `now`, `actor`, `subject`; a declared 409 code) and `set` (fields it writes,
from CEL); a blueprint declares `relations` (to-one or `many`) and `locks` (fields frozen while a CEL condition
holds, for updates and commands). All of it is type-checked when the pack loads. The kernel checks inputs first
(422, no record needed), then 404, lifecycle, subject, guards, locks and access, reads related records under the
caller's view rule (hidden ⇒ 403), share-locked until commit in a fixed order (rule R2; a deadlock between guards
across entities is retried once, then answered with the retryable 409 `write.contended`), and keeps the inputs in
the trail. `Records::dry_run` runs a unit of work and rolls
it back; `POST /v1/commands/{entity}/{id}/{command}?dry_run=true` exposes it. The tutoring pack's cancel now needs a
reason (detail for "other") and is refused once the end has passed; sign stamps `signed_at` through `set`; a signed
report is locked. Left for 3b: rules on create (record rules such as end after start), type-checking derived rules
and timers, and the provider move (it needs timers rescheduled after commit, which the generic command route does
not do: a command that needs module work after commit goes through its module's route).

**Steps 3b and 3c status (built, branch `feat/guards-concurrency`).** A blueprint declares `rules` (CEL over
`record` as written, `related`, `now`, `actor`, `subject`; a declared 409 or 422 code), type-checked at load and
checked by the kernel on the row returned by every create, update and command, in the write's transaction, so every
writer through `Records` (records API, commands, batches, dry runs, flows, timers, module routes) is held to them.
The tutoring pack's occurrence (end after start) and period (end on or after start) rules replace the module
checks; a report must have the beneficiary and site of its occurrence (cross-record, through `relations`). Field
guards by state and by value are the 3a `locks`, unchanged. Derived rules and timer conditions are type-checked
against the runner's variables. Every blueprint table has a kernel `version` (1, then one more per update and
command); a plain update, and a command with fields of its own, must send the version it was computed from (422
`record.version_required`), and another one is refused with 409 `record.stale`. Left: the provider move (still
needs timers rescheduled after commit, see 3a); merge rules for offline writes belong to the upload queue (ADR 016
amendment); renderer forms must send `version` back (step 5).

**Step 4 status, rules for every writer (built, branch `feat/conflict-rules-every-writer`).** Every path that
writes a record was audited (records API, commands, batches, dry runs, automations, job units, module routes and
timers, seeds); none skipped the record rules or the version check, and now none can: a blueprint record is written
by `s_create` and `apply` only, `apply` takes the version-checked row and checks the rules itself, the plain
builders refuse blueprint tables, and fitness `write_paths` refuses a new write path that skips them (lesson
cw-1). Left for step 4: declared conflict rules over other records (overlap of a provider, a beneficiary or a
Resource) and capacity, which will be record rules read in the same unit of work, so they hold for every writer by
the same path; refusal params filtered through the caller's access residual; severity.

**Step 4 status, conflict rules (built, branch `feat/conflicts`).** An entity declares `conflicts` (range
fields, the fields that each occupy it, ignored states, a declared 409); the tutoring occurrence declares room,
provider and beneficiary, cancelled and archived ignored, `occurrence.conflict`. The kernel checks it in the write's
transaction in its two record writes, so every writer is held to it, with S10's design B (sorted advisory locks,
then the lookup). Adjacent slots pass; the refusal lists the conflicting records the caller may see and counts the
others (`hidden`, GA17); a dry run answers the same. A series and its occurrences are one unit of work, and the
occurrence and series routes take `classroom_id`. Tests `crates/server/tests/conflicts.rs` (T3a, T6's conflict
clause, P2, P8, concurrent writers), mutations `tests/mutations.d/conflicts.yaml`. Left (lesson conf-6): capacity
above one and the room's `warn` severity, and group edits whose intermediate state overlaps (refused).
Added 22 Dec 2026: `conflicts.roster` names the participations that also take the slot (an event's organisers) and the
fields naming people who run it (`with`: provider and substitute). One of them in two live sessions is refused,
whichever they are in each, when either side is written; the clash is named `participation` in `on`.
Same day: a session is cancelled before its start only (`occurrence.already_started`); one-offs are entered back to
`occurrence.entry_back_days` (`occurrence.entered_too_late`); a room with fewer seats than the learners of its session
warns or refuses (`occurrence.room_seats_policy`, `occurrence.room_too_small`), the parts of a joint session in one
room counted together: everyone on them, and the places a part keeps for people not named yet.

**Step 5 status (built, branch `feat/command-preview`).** Every generic write (`POST /v1/records/{entity}`,
`PATCH /v1/records/{entity}/{id}`, `POST /v1/records/{entity}/{id}/{command}`, `/v1/commands/...`) takes
`?dry_run=true`: the kernel's dry-run unit of work, same refusals, nothing written. Records forms (create, edit and
blueprint commands with their declared inputs) preview the write as the user edits and show the server's refusal at
the field it names; the renderer holds no field rule. Every refusal at once (branch
`feat/conflict-rules-every-writer`, lesson cw-2): a write and its preview answer all the refusals of the stage that
refused it (fields and inputs, guards, locks, record rules), each with its declared code, listed in `errors`. Left:
the renderer still shows the first one (lesson C132).

**Step 7 status (built, branch `feat/series-calendars`).** Config has an org-unit level (ADR 011 amendment):
`Settings::setting_at` resolves a key at a unit along its own branch of the org closure, nearest first, or as the
union of the branch for list keys; admins set unit values for their tenant's units only. Calendars are the
`calendar.closed_days` key (`date_list`, `inherit: union`): a site's closed days are the tenant's plus every unit's
above it. A series skips them and its period's closed days unless its `closed_day_policy` (default from
`series.closed_day_policy` at the site) allows them; one-offs and "this" moves onto a closed day are refused
(`occurrence.closed_day`) unless allowed (`closed_day_allowed`); a set with no date left is `series.no_occurrence`.
Rule sets: extra rules each from their own first day (A/B weeks) and explicit dates, split between the two parts
of a "this and following" edit without duplicates. An occurrence may be edited on its own back to
`series.retro_edit_days` site-local days at its site (a ceiling key), never before its period's start. A series has its own last day (`until_on`,
a commitment's end); `POST /v1/series/{id}/extend` moves it and adds only the missing occurrences (replay and
concurrent runs add each once). `POST /v1/pairs/{id}/extend` does it for every series of a pair, active or paused, and
`POST /v1/pairs/extend` for several pairs, each on its own (at most `series.extend_max_pairs`): a date whose slot is
taken is left out and reported, the others are planned, and the pair's commitment end follows; past the series maximum the pair is refused, and a series whose period ends first is reported. A series' `roster` gives every generated occurrence its participations. Left
(lesson series-cal-6): the commitment entity (step 1) and calling `extend` from a flow when its end changes
(automations cannot run module code yet); removing
occurrences after a shortened last day (cascades, step 8); a scoped right for site managers to edit their own
calendar.
`POST /v1/pairs/plan` plans several pairs in one run (at most `occurrence.plan_max_pairs` lines): a line names a pair and a
time, and gets one session, or a series with `repeat`. Each line is the single plan under the caller's own rights, on its
own: one refused (a slot taken, a pair ended) says why and the others are planned. Its preview tries each line alone, so two
lines that clash with each other show it only in the run.
The tutor of an active remote pair may plan one session of it themselves (`POST /v1/pairs/{id}/sessions`, off by default:
`occurrence.provider_plans`): the people, the school and the mode are the pair's, and every check of a new session holds.
**Step 8 status (built, branch `feat/occurrence-parent-child`, lessons opc-1 to opc-5).** A joint session is an
occurrence of kind `joint` (the parent of one slot) with one child occurrence per provider (`parent_id`). Generic
kernel feature `cascades` (ADR 018 amendment, tier 1): a blueprint declares, per relation, a command run on the
related records when one of its commands runs, fields copied to them when a write sets them, or a re-derivation of
the record a child points at; all in the triggering write's unit of work, through the one command and update paths,
for every writer. The tutoring occurrence declares: cancelling a joint session cancels its open children (a replay
changes nothing; a child the caller may not change refuses the whole write, `cascade.refused`); its new slot or
room goes to its planned children (a move by running `move` on each planned child, so every child's people are
told once); a child created, changing state or leaving re-derives it. Its status is the `joint` variant's derived
rules over `related.children` (under way, done, missed, cancelled once every child is). Moving one child on its own
detaches it (`move` keeps `parent_id` only when the child lands on its group's slot) and writes neither the session
nor a sibling. A child joins only a planned joint session (`occurrence.parent_not_planned`). The parent's derived
status can reveal whether a hidden sibling is still open; accepted, the lead tutor already shares the slot.
`GET /v1/occurrences?nested=true` nests each listed joint session's listed children under it (a caller's view
only, so a tutor never sees a sibling). T4 and the sibling scope probe: `crates/server/tests/joint.rs`. Since the
merge with step 4: a joint session and its children share their slot (conflict `group`, opc-6), and automations skip
the joint session itself (new versions). Left: the dissociation cascade (T7), nested rows in the calendar block
(step 14), group members filling the conflict lookup's related-read page, and people of the joint session who are on
no child losing its reminders. Follow-ups since: a series edit moves a joint session by `move` (ps-4); the conflict
lookup never lets a group's own members fill its page (ps-3); a child keeps its group's slot
(`occurrence.not_in_group_slot`) and leaving a group is checked for conflicts (s8-1, s8-2); a cascade's
`command.related_too_many` counts only what the caller sees (s8-3). Still open: reminders for joint people on no
child, and the T7 dissociation cascade (ps-6).

**Step 9 status (built, branch `feat/lifecycle-variants`).** One entity, several lifecycles (ADR 018 amendment):
a blueprint's `variants` are chosen through `applies_when` by fields fixed at creation (`variants.by`; a new
targeting dimension `kind` beside `mode`), checked at load so every value combination finds exactly one variant;
the kernel runs each record's variant on every write and refuses an update or command naming a fixed field
(`field.immutable`, tier 1, mutation-checked). The tutoring occurrence's `kind` and the step 1 `delivery_mode` choose
one of five variants over one state list: in-person tutorial (attendance recorded on site, settled after the overrun
grace), remote tutorial (presence from join webhooks, under way once the join window opens), in-person meeting (held
when someone is recorded present, settled after the grace, opens its report), remote meeting (opens with the join
window, no report) and field event (done by the clock after the grace). An in-person session is settled again when its
attendance is recorded or corrected later, and its group with it (lessons `sout-*`). A settled remote tutorial is
answered for: its provider says once, within the agency's window (`justify_until` = end plus
`occurrence.justify_window_minutes`, 7 days by default), that it took place or who was absent and why; staff correct
the answer or allow a new one; lists filter on `justification` (lessons `absj-*`). What screens show beside the outcome
(`to_launch` while the call is open before the start, `closed` once the whole report of a session held in person is validated) is a `mark`: a field
the derivation writes by its rules, that no state, guard, lock or record rule reads (checked at load); lists filter on `stage` (lessons `sta-*`). Derived instants with
offsets (`instants`: `opens_at` = start minus `occurrence.join_window_minutes`, `closes_at` = end plus
`occurrence.overrun_grace_minutes`) and derived rules over related records (`related`, capped by
`occurrence.related_read_max`). Left: per-variant command lists, a per-variant dead-end check (GD6), variants in
`/v1/meta`, parent status from child occurrences (step 8 adds the parent/child relation; the rule is then a
`related` rule). Open item: metrics should filter by `kind` once packs add non-tutoring kinds; that needs a v2 per
metric and a declared retirement step in S8 (v1 metrics keep their meaning; lesson lv-7).

**Step 10 status (built, branch `feat/commands-as-config`).** Config, plus two small generic features. Cancel:
the `session_cancelled*` automations tell the pupil and the tutor, on site also the volunteers on civic service who take
part (not of a field event, which they may not view), and the family by SMS when the tutor cancelled; for a remote
tutorial the family and the tutor by an email each, whoever cancelled. Whoever cancelled is left out, except that the
family's SMS goes to the first guardian who can be reached. An ended pair tells the pupil and the tutor once, and the
volunteers of each session; staff tell the family (lessons `kmsg-can-*`); a second cancel is refused and sends nothing; a cancelled session's report is locked (`occurrence.cancelled`)
while the cancel of a session with a draft report still passes. Move: `occurrence.move` is a blueprint command
(new slot as inputs, a reason, guards for not started, to the future and another slot, `overridden` set), for the
session's provider and staff; the new automation trigger `command_run` sends the move messages for that command
only; the kernel plans the moved session's timers in the move's transaction (PR 24); `Idempotency-Key` on command routes answers a replay within
`command.replay_window_minutes` with the first result (kernel table `command_replays`, in the write's
transaction, per actor). Participants: a pair's provider must hold the tutor role and its referent a staff role
(record rules over memberships); the referent changes through `change_referent` with a reason. Not built (lesson
cmd-6): the cascade on dissociation (an automation action over related records, step 8), the one-off in a pair
(the occurrence routes do not write `engagement_id` yet), and conflict refusals of a move (step 4).

**T7 status (built, lessons `pec-*`).** Ending a pair finishes the job in the command's unit of work, declared as
`cascades` in `blueprints/engagement.yaml` and run as the principal `pair_end`: its planned sessions that start after
now are cancelled (reason `other`, detail `pair_ended`), the past ones and the one under way stay, and so does a joint
session, which other pairs share; the provider gets one place back in every ledger they keep (never past the places
less the pairs still live); neither person has a follow-up manager until staff name one; the pupil and the tutor are
told once in the app (`pair_ended`), and the staff tell the family. A tenant without matching has no ledger to give
back to. A second end is refused.
Naming a pair's referent, at its create or by `change_referent`, makes them the follow-up manager of its two people (cascade
`assign`, principal `pair_referent`); with several pairs, the last one named counts.
Where the agency asks for it (`engagement.pause_quiet`, off by default), once a day during a school year, a remote pair
whose two people have no remote session held or planned for `engagement.quiet_days`, counted from the first day of that year at the earliest, is paused by itself and marked
`auto_paused` (`mod_occurrences::idle`). It resumes by itself once one is planned, unless the two have another active
pair. Staff who pause or resume it clear the mark: a pair they paused stays paused.

**Step 12 status (built, branch `feat/matching`, ADR 022).** A new module crate `mod-matching`, module `matching`
(needs `scheduling`), on two new entities of the tutoring pack: `capacity` (the ledger: places and places left per
provider, changed only by commands, so the trail is the ledger) and `proposal` (a provider proposed for a
beneficiary on a weekly slot, with its score, the rules that gave it and an expiry). The matcher is pack config
(`packs/tutoring/matching.yaml`): a window of the provider's availability must cover the slot on the start date, the
ledger must have room, and three weighted rules score (same site, places to spare, a snug window). Routes:
`POST /v1/matching/proposals` (saves the best candidates as proposals), `POST /v1/matching/proposals/{id}/accept`
(creates the pair and takes a place in one unit of work), `POST /v1/matching/group-drafts` (writes nothing) and
`.../confirm`; declining is the generic command route. Candidates are selected in SQL inside the caller's view (a
site coordinator is never proposed another site's provider), and two concurrent accepts of the last place cannot
both commit (T8). Proposals are created by the module only and the rule weights are registry keys (review round 1). Left (lessons
`match-10`, `match-12`, `match-13`): availability exceptions and taken slots as constraints (an `exists` filter term
over a relation), expired proposals moved by a timer, places released when a pair ends (step 8). E8 (Playwright) waits for a matching screen.

**Step 13 status (built, branch `feat/reports`).** Module `reporting` (crate `mod-reports`, needs `scheduling`;
lessons `docs/lessons.d/reports.md`). A report has one `report_section` per party of its occurrence in a role of
`report.section_roles` (G13) and, in each, one `report_score` row per party in `report.scored_roles`: a child table
that references its section, follows its site and author (record rule) and freezes with it (a lock reading the
parent, G19). They open by themselves once the session is settled, in a job of their own (`on_enter`, `opens`); the
session's own provider and beneficiary count while nobody is known to have come in their role.
`POST /v1/reports/{id}/sections` opens them too (idempotent: a later roster addition gets its rows), for
a caller who sees the report, while the report is a draft; the rows are written by the flow principal (the timer's, in the job). Sections and
scores are then written through the generic records edge. Validation and correction (G14–G16): the author hands in a
complete section (`hand_in`, subject only), a coordinator of the site validates it (`approve`) or sends it back with a reason, and
reopens a validated one for a correction; nobody does either to their own section (four eyes, the only way to keep
validation to staff with Cedar's view/edit/create). Deadlines: the occurrence's end plus `report.section_due_days`
local days, stamped when the section opens. Reminders and the daily notice are automations: each tutor of the session who
has not handed theirs in is asked twice, `report.reminder_first_minutes` and `report.reminder_second_minutes` after
the report is asked for (`report_asked_at`: once the session is over, or when somebody says later that it took place) (`report_reminder_first`, `report_reminder_second`), anybody else who writes a section at its deadline
(`report_section_overdue`), and an author hears that theirs is validated (`report_validated`). A section handed in with an overall rating of
`report.low_rating_max` or less is told once to the coordinators of its school, before it is validated
(`report_low_rating`): it says that a low rating was given, so an email held overnight still leaves when the rating was
corrected meanwhile, and a report already out of sight when it would be told is not told later; `staff_report_digest`; the daily site staff report itself is `GET /v1/report-digest`
(per site: overdue, due today, returned, waiting for validation, validated that local day), read under the reader's
view. Left: G3 (attendance locked once validated) and G17 (a roster change reopens a handed-in section) need an
extension point for a module to lock or act on another module's entity (rep-8, rep-9); the report's own `sign` is
unchanged and does not yet require its sections validated; screens are step 14.

Native screens (mobile list, calendar, attendance) need the native records blocks and a native calendar block: about
6 more hours after step 14, outside this test (§7). Generating the scope probes from the access schema is ADR 023
work, not a step here; until then the probes of §6.2 are hand-listed.

### 5.2 Timed cut (the test itself)

The cut is the steps marked "Cut" above: 0, 1, 2, 3a, 3b, 3c, 4, 5, part of 10, part of 14 and the core tests of 15,
**about 26 agent-hours**. It proves the hard parts (conflicts for every writer, durable notifications, command
guards, concurrency, refusal semantics, scope) and leaves groups, variants, bulk, series extension, matching and
reports as platform work that follows. Tests that need steps outside the cut are not marked core in §6. Parity
reached by the cut: about 85 of the 209 items (40 %), counting the 41 covered on main since step 0.

### 5.3 Flows on Postgres: proposed amendment to ADR 008

Decision for phase 1, now recorded in ADR 008 and ADR 007 (amendments of 26 Nov 2026):

1. **No in-process engine.** Phase 1 runs flows and timers on Postgres only, behind the ADR 008 interface (flow
   declaration, start, signal, timer, step with idempotency key), so Restate can replace the implementation later
   without changes in modules, packs or tests.
2. **Transactional outbox** (branch `feat/messaging-delivery`): a command writes its events in the same
   transaction as its records; a relay delivers them to flows and channels.
3. **Durable timer and job table**: one row per timer or job (tenant, due instant, flow, version, key, attempts,
   lease owner, lease expiry). Workers claim due rows with `FOR UPDATE SKIP LOCKED` and a lease; an expired lease is
   reclaimed; a row fires once even with two instances (GO4). Timers honour the tenant's test clock (ADR 023).
4. **Idempotency keys** on every step and send: (flow run, step, recipient, channel) for messages, the command key for
   writes; a replayed event or a retried step produces nothing new (GM2).
5. **Pinned flow versions**: a run keeps the version it started with; publishing a new version affects new runs only.
6. **Same rollout rules as ADR 008**: shadow mode, pause per tenant and platform-wide as declared config, schedules
   with a time zone.
7. Revisit: move to Restate when flows wait for external signals across days at volume, or when the job table's
   claim latency or lock contention exceeds a declared budget on the shared runner.

Check: test `two_instances_fire_each_timer_once` (two workers on one database, 1,000 due timers, each fires exactly
once, a killed worker's leases are reclaimed), plus the replay test T12.

## 6. Acceptance tests

API tests are Rust HTTP tests beside `crates/server/tests/slice1.rs`, on scenarios seeded through real commands, with
the test clock and channel capture (ADR 023). Playwright runs against the real API at two agencies. **core** = part of
the timed cut. A test that asserts "nothing happens" first asserts the positive case on the same data (it would pass
by construction otherwise, GQ1).

### 6.1 API

| # | Test | Items | Core |
|---|---|---|---|
| T1 | Series from the 31st with closed days and a provider commitment ending before the period: last day of short months, closed days skipped unless the series allows them, stops at the earlier end; all dates closed → `series.no_occurrence` | A8–A14 | |
| T2 | Extension: two concurrent commitment-end saves for three pairs, one occurrence moved and one cancelled: only missing dates added, none on the moved day, conflicts skipped and reported, replay is a no-op after a first run that added the expected dates | A30–A32 (feature-gaps edge 2) | |
| T3a | Conflicts on create, edit and series (the flow writer arrives with the extension flow, step 7, outside the cut): each accept case is paired with a refusal on the same data shifted by one minute into the overlap (adjacent slot accepted / overlapping refused; series onto its own slots accepted / onto another series refused); refusals carry the visible conflicting records | E1–E5, C2 | core |
| T3b | The same rule through bulk create and group edit, including the sibling case | C3, C4 | |
| T4 | Group: cancelling a parent cancels the children and frees the room; editing one child never conflicts with its sibling; moving one child detaches it | A22, A23, F6, F11 | |
| T5a | Cancel: reason required, detail required for "other" (`command.input_required`); a report write then 409 `occurrence.cancelled` (attendance and roster writes join this test with step 13); the first cancel sends exactly one message per recipient and channel, a second cancel is 409 and sends nothing | F1, F5, F20 | core |
| T5b | Cancel side effects: pairings and unstarted report dropped, room freed | F4 | |
| T6 | Provider move: only a participant provider; this occurrence only (other scopes 400); reason required; start in the future; same slot refused; conflict 409 with no message; a valid move sends exactly one message per recipient and channel and one trail entry; the replay within the window returns the first result and sends nothing | F10, F12–F14 | core |
| T7 | Cascade on dissociation: past kept, the session under way follows the declared rule, future cancelled with one message per party, capacity released, beneficiary assignable again (feature-gaps edge 7) | B5, B6 | |
| T8 | Matching: no proposal names a candidate the caller may not see; capacity never negative under concurrent accepts (ADR 022); range must cover the slot; full providers excluded | B9–B15 | |
| T9 | Attendance and reports: attendance locked once the report is validated; a roster change reopens a submitted report and is refused on a validated one; per-provider sections; only staff validate, from submitted only | G3, G13–G17 | |
| T10 | Derived status per variant at the boundaries: meeting with only the animator, field event without presence, finalisation held during the overrun grace, "to launch" at start minus the join window | G6–G10, K1 | |
| T11 | Threshold alert with moves and a replayed cancel event: exactly one alert to the provider and one to the referent, nothing to the family; a move is not a cancel (feature-gaps edge 10) | F19 | |
| T12 | Notifications: the first run of a golden scenario sends exactly the expected messages (one per flow step, recipient and channel); replaying every event then sends nothing new; the family message on a provider cancel, none on a staff cancel (after asserting the provider-cancel case sends one) | J1–J12, F18 | core (F18 and replay) |
| T13 | Record rules: end before start refused on every writer; a stale version refused with `record.stale` (the same write with the current version succeeds); an unknown filter value 400 | A2, A36, H28 | core |
| T14 | Field guards: a one-off in a pair accepts only slot, notes and closed-day flag changes; every other field `field.not_allowed`. Mutation-checked: removing the guard makes the test fail | A33, A34 | |
| T15 | Two instances: each timer and each job fires once; a killed worker's leases are reclaimed (§5.3, GO4) | K6 | core |

### 6.2 Scope probes (hand-listed, mutation-checked)

Hand-listed until the ADR 023 generator exists. Each probe must fail when its policy condition is removed (GQ1, S13):
- **P1** a family member lists and opens only their own children's occurrences; another family's occurrence is 404
  on get, move, cancel and report, also for occurrences added by an extension. **core**
- **P2** a site coordinator sees only own-site occurrences, rooms and groups; a room clash with another site's
  occurrence is refused without that occurrence's id, title, site or time (only a hidden-conflict count). **core**
- **P3** a remote coordinator may cancel any remote tutoring occurrence but not an in-person one, nor a meeting they
  neither lead nor manage.
- **P4** a provider moves and cancels only occurrences where they are the provider; a provider or family member
  cannot create a meeting or an occurrence (deny by default). **core**
- **P5** a manager change refuses a party without a manager membership (relationship end kinds).
- **P6** a child profile cannot read a sibling's occurrence by id; acting for a child needs the relationship.
- **P7** row flags (move, cancel, attendance, report) equal the command outcome for every role and row on the golden
  tenants (GA5); mutation-checked by changing one command's `from` list without the flag code.
- **P8** provider and beneficiary clashes: a coordinator of site A planning a provider (or a beneficiary) who is
  already booked at site B is refused, the refusal names no site-B record, and the dry-run pre-check returns the same
  hidden count. **core**

### 6.3 Playwright (two agencies, real API)

| # | Journey | Core |
|---|---|---|
| E1a | Create a weekly series with a room; the preview shows the count and end date; a conflict is shown in the form before submit and the save is refused while it lasts | core |
| E1b | The same with a group of two providers | |
| E2 | Edit "this and following" from the 3rd occurrence: earlier ones unchanged, later ones moved, a cancelled one stays cancelled | core |
| E3 | Cancel with reason "other" (detail required), then the row shows cancelled and its actions are disabled with reason texts | core |
| E4a | A provider move appears in the detail's history tab with the reason | core |
| E4b | Remote and in-person in the same tenant, switched by mode: other tabs, statuses and labels with zero code | |
| E5 | Calendar month and week: one entry per occurrence across the DST change, closed days shown, item opens the detail | core |
| E6 | Filters: period chips, custom range, multi-status, provider and beneficiary pickers, current period by default; export rows equal the list total | |
| E7 | Attendance entry with reasons; report sections per provider; validation locks attendance | |
| E8 | Matching: propose, accept, the pair and its series appear; capacity counter decreases | |

### 6.4 Screenshots to capture

At both agencies, desktop and the compact size class: list (table and cards), detail with participants and history
tabs, create form with a live conflict warning, recurrence preview, cancel dialog, calendar month and week (one with
the DST change), the family's inbox after a provider cancel, and one refusal text for each of the proposed codes
`occurrence.conflict`, `command.input_required` and `occurrence.cancelled`. Outside the cut also: group row expanded,
attendance dialog, report with two provider sections, matching proposals.

## 7. Left out on purpose

| Item | Reason |
|---|---|
| Session settings nobody reads (overbooking, report deadline, auto close and others); room availability rules never read (C9, C10) | GC1: declared keys must have a consumer; parity with dead config is a regression |
| Late-cancellation deadline (F3), replacement provider and make-up sessions (F17) | Not in the reference; the domain model supports them (BookingRule, substitute participation) when a pack asks |
| Video room lifecycle: provisioning on create, closing on cancel, join window, observer role, guest token (C11, K7) | A port of its own (ADR 010). Presence keeps arriving through the normalised join webhook that slice 1 already has |
| AI report from a recording (G26) | Needs a transcription port with per-record scope (feature-gaps #66), not planning |
| Gamification points on report submission (G24) | Not planning |
| External calendar sync (H26) | A port of its own, after the calendar block |
| Device-local reminders (J11) | Client-local; server reminders cover the need |
| Programme supply and demand rates (D4) | Analytics, through the metrics catalogue (ADR 013) |
| User-configurable filter visibility (H18) | Low value; filters come from screen config per role |
| Inline creation of a reference from the session form (A39) | A generic "create related record" picker is wider than this test |
| Manually closed in-person lifecycle (G9) | Every variant is derived and timer-driven (GD7) |
| Native screens | Generic native blocks, about 6 h after step 14, outside this test |

## 8. Guards that apply

From [guards.md](guards.md). "Check" says what holds the guard here: **enforced** = an existing check in this
repository; **this module** = a test of §5.3 or §6 that the build adds; **planned** = the check belongs to a lesson or
ADR and is not built by this module; **proposed** = the check exists only as a proposal in guards.md.

| Guard | How it shows up here | Check |
|---|---|---|
| GD10 series overrides and regeneration key | Extension never duplicates or revives | enforced (C1); this module (T2) |
| GD12, GT15 periods; UTC plus zone | Period and commitment horizon; DST | enforced (edge 1, edge 3); this module (T1, E5) |
| GC10 schedules only in flow declarations | Reminders and thresholds are declared timers | proposed (source scan) |
| GD11 one command, one transaction | Series, cascade and bulk writes | enforced (C2) |
| GD15 every writer checked | Conflicts and field guards for create, edit, bulk, group edit, flows | this module (T3a, T3b, T14) |
| GA8 no catch around access checks | Modules cannot swallow a refusal | proposed (source scan) |
| GD5 causes per transition | Flows and timers act as system principals | enforced |
| GD6 variants without dead ends | Four lifecycle variants | planned (dead-end check) |
| GD7 derived status by timers | No reconciliation jobs | enforced (edge 4); this module (T10) |
| GD8, GD9 behaviour flags; classification as attributes | Type flags; subject families on reference rows | planned (H6); proposed (source scan) |
| GD13 canonical change detection | An unchanged roster or the same slot raises no change event and no message | proposed; this module (T6 same slot, T5a) |
| GD16, GD17 references to the engagement; declared cascades | Manager change followed; dissociation | planned (H8); this module (T7) |
| GD18 one model for both modes | Mode is a variant, never a copy | planned (H5, H10); this module (E4b) |
| GT7 ids are typed references | Room, engagement, series, parent occurrence, resource fields are `ref` | proposed (manifest validation) |
| GT9 one deletion vocabulary | Archive, no soft-delete column | proposed |
| GT13 versions | Stale writes refused | this module (T13) |
| GT14 filter and page in the query | Status and period filters | enforced after the back-office branch (records tests) |
| GA3 scope bugs | Probes P1–P8 | hand-listed here; generated suite planned (ADR 023) |
| GA4 no route without an action | Move, preview, job status, inbox routes map to kernel actions | planned (route registry test) |
| GA5 flags equal outcomes | Row flags | this module (P7) |
| GA6 no client-set status or proof | Status only by commands and timers; presence only from the join webhook | enforced (`kernel_owned_field_is_refused`); proposed for proof attributes |
| GA9, GA10 acting for; `subject_only` | Family views; report sign | enforced (S11, S12) |
| GA15 relationship ends | Manager change | this module (P5) |
| GA16 expected role × action matrix | Seven role families | planned |
| GA17 404 / 403 / 409; no existence leak | Conflict refusals list only visible records | enforced (R1); this module (P2, P8) |
| GA18 menus select, never grant | Tabs and actions | enforced (S5, S19) |
| GC1, GC2, GC3, GC4, GC7 declared config | Planning keys consumed; no environment switches; flows declare `enabled`; limits from config; effective value per org unit | enforced (H2, overlay test); planned (GC2, GC4); proposed (GC3) |
| GM1 recipients relative to the record | Cancel, move, reminder flows | planned (manifest `notify.to`) |
| GM2 exactly once | Replay sends nothing | this module (T6, T12) |
| GM3 delivery status from the outbox and provider events | "Sent" is never stamped apart from the send | proposed (adapter conformance) |
| GM4 capture outside production | Every planning message | planned (adapter sandbox) |
| GM6 typed template variables | Move and cancel messages carry typed slot, reason and names | proposed (publish check) |
| GM7 one event catalogue | Flows, inbox items and templates name catalogue events | proposed |
| GM8 guardian fallback | Messages to a child go to the guardian | enforced (S17) |
| GU1, GU2 no page copies; no per-entity components | Calendar and history are blocks | planned (H4, H5) |
| GU5 refusals by code | Every planning refusal | enforced (R1 registry) |
| GU6, GU11 async states; derived test ids | Calendar and form blocks | proposed |
| GR3 day-boundary zone | "Today", "this week" and period chips use the declared zone | proposed (manifest `day_zone`) |
| GR5, GR6 tiles and exports equal lists | KPI counts and CSV | proposed; this module (E6) |
| GQ1 checks must be able to fail | Positive preconditions; mutation runs | planned (S13 runner); this module (§6 rule) |
| GQ2, GQ3 test clock; scenarios through commands | Reminders, absences, thresholds; seeded scenarios of step 15 | enforced |
| GQ5, GQ7 no shared accounts; specified behaviour | Scenarios create their data; reference bugs not copied | proposed |
| GK4, GK5 reason codes; unknown fields refused | New codes in the registry; command inputs refuse unknown fields | enforced (GK4); proposed (GK5); this module (T5a) |
| GO4 one owner per firing | Durable timers and jobs | this module (T15) |

Reference bugs the tests pin down so they are not reproduced: a family reading every family's sessions (P1); a
manager change accepting a non-manager (P5); a room conflict between siblings of one group (T3b, T4); an extension
adding a session on a moved day (T2); meeting times shifted by the UTC offset (E5); bulk creation skipping the room
check (T3b); a cascade cancelling sessions its own transition table refuses (T7); a status filter applied after paging
(T13); an unchecked end before start (T13); a "remove" permission checked against the "add" flag (P4); providers able
to create meetings (P4).

## 9. Biggest risks

1. **Conflict rules in the unit of work under concurrency.** Two writers can pass the check together. An exclusion
   constraint on (resource or party, time range) is the reliable answer but needs one row per (occurrence, party)
   range; its cost and lock behaviour under bulk series creation must be measured early (step 4). Filtering refusal
   params through the access residual adds a query per refusal.
2. **Durable flows on Postgres** (§5.3) are the largest step and on the critical path of the cut. They depend on the
   outbox branch; if it is late, step 2 grows. The lease and claim design must be measured with two instances on the
   shared runner.
3. **Lifecycle variants plus parent/child plus series** interact (a child of a group in a series, moved alone, in a
   variant with an overrun grace). The combinations are where the reference's bugs are; T2, T4 and T10 must cover the
   crossings, not each feature alone. None of this is in the cut.
4. **Gap work not landed or landed differently.** Checked at step 0: the back office, rich filters, references,
   `applies_when` and module wiring have merged as assumed. The public residual renderer (PR 19) is still in review;
   step 4 needs it for refusals filtered through the caller's view.
5. **Matching candidate query cost** (CEL to SQL plus the access filter) is still unmeasured (ADR 022).
6. **Parity judgement.** The reference's rules disagree with each other (two holiday scopes, conflict checks that
   depend on the path, three cancel reason lists). Each choice here is a product decision to confirm, not a copy.
