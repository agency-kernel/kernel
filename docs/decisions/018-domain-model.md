# 018. Universal service-agency domain model

- **Status:** accepted
- **Date:** 2026-11-26

## Context

The core must serve tutoring, home care, training and other agencies without hard-coding one of them.

## Decision

Adopt the model in `docs/domain-model.md`: Account separate from Party; payer, beneficiary and requester as separate agreement roles; effective-dated rates, roles and relationships; ledgers for credits and balances; frozen copies on invoices and signed records; optional Engagement; one Charge per participant; Payout as a module off by default; Evidence and Claims as capability ports.

**Added 26 Nov 2026:** Period and Campaign (ADR 021), derived status, Proposal (ADR 022), actor and subject,
profile session and guest principals, occurrence parent/child with cascade rules, anonymous participation, capacity
per household or agreement, regeneration key, inbox item. See `docs/domain-model.md` §8.

**Added 26 Nov 2026 (configuration audit):**
- **Transitions declare their cause:** each transition lists what may trigger it (user command, timer, webhook
  event, flow, reconciliation). Timers and webhooks act as **system principals** with their own Cedar policies; the
  trail stores the cause.
- **Lifecycle variants:** one entity may have several lifecycles chosen by a CEL expression over fields fixed at
  creation (type, format, delivery mode), with shared state ids so lists and metrics span variants.
- **Synthetic flag** on Party and Account (ADR 023).

**Added 26 Dec 2026 (row k-call-guests part 2, owner decision FF):** the **guest principal** of §8 is built for one
case, a guest's join to an online session's call. A guest is nobody in the tenant: no account, no party, no actor,
no role, and nothing in a record names them. Their right is a guest link (`occurrence_guest_link`: made by an
organiser of the session while the agency has `video.guests.enabled` on, valid `video.guests.valid_hours`, 24 at
most, never past the join window, revocable), whose secret is kept only as its SHA-256. The guest principal reads
and writes no record itself: the scheduling module checks the link and writes the join's trace
(`occurrence_guest_join`) as its flow principal, and the guest gets only a video token, camera and microphone, until
the link's end or the window's close, whichever comes first. Any other use of a guest principal is a change here.

**Added 26 Dec 2026 (row k-call-guests parts 3 and 4):** an organiser hands a link out as the guest's address: the
app's own address with the mark `?guest=<agency name>` (the name of its look's files, as every app address carries
it) and, after `#`, the agency's id and the link, so the secret never reaches a server in a URL, a log or a referrer.
That address opens the guest's join page in the same client, outside the signed-in shell: it loads no signed-in
state (no sign-in, settings, screen document, rows or crash reports), reads only the agency's look and call words
(static files the build writes beside the look), and calls only the guest's join, the link in its body. Every
refusal is the one same line. The guest's call is camera and microphone only, without the call's chat, board, hands,
background or screen share, whatever the answer says. Guests stay off by default (`video.guests.enabled`).

**Added 27 Dec 2026 (row k-person-history): a change keeps the values it moved.** A blueprint names the fields whose old
and new value stay in the trail (`history: { fields, roles_key }`), written in the change's own transaction whoever makes
it: an update, a command, a copy that follows its source. Only a field whose value moved is kept, and a creation keeps
none: the record holds it. The pack leaves out free notes, so words taken back are gone. The reason typed for an exit is
kept, on purpose: the history says why a status changed.
- **Who reads them:** the roles the tenant lists under `roles_key`, each on the records that role reaches by itself. An
  internal field also needs `view_internal` in a listed role. A reference is left out when the reader cannot see what it
  named before or after, and an id that names no table is refused at load. An entry the field masks already hide from a
  reader (ADR 004) stays hidden: on a person, an update shows only to a role with `view_internal` there; the others read
  the steps of the sign-up. Whoever reads an entry without being listed sees it without its values.
- **All records in one list** (`GET /v1/history/{entity}`, added 30 Dec 2026): the entries of every record a listed role
  reaches, newest first, by time and by action. Each is read as the record's own history serves it, so the list shows
  nobody more than record by record; someone who is not listed reads none. A page's `next` is the time of an entry its
  reader sees, and a page ends between two transactions. What a reader may read of the records of a page is asked once
  for all of them, so a page of many people costs about what a page of the list of people does.
- **A name stored short** (`shorten`): once a write stores it short, its change leaves no value and those of the record's
  earlier entries go, so the whole name stays nowhere.
- **Not kept:** files (their digests are), the fields a tenant added (ADR 038: set or cleared, never the value).
- **Erasure:** the values are personal data. Whatever empties a person's record empties `trail.changes` of its entries.
- **Sign-ins** (`history.sign_ins`: the field naming the record's person). When a member uses the apps, a line in `sign_ins`
  holds the time and the kind of device, system and browser: no address, no page. At most one each
  `people.sign_in_every_minutes`, for the roles in `people.sign_in_roles` (parents are not among them by default), deleted
  after `people.sign_in_days`. The same roles read them on the same records, while the person still belongs
  to the unit the record sits in, above it or inside it: once they moved, an old record tells nothing. A look on somebody's
  behalf (assisted access, a guardian acting for a child) is the helper's own use. The line is written beside the request:
  no request waits for it or fails with it. A suspended agency's lines are deleted once it is open again. Whatever erases a
  person must delete their lines (ADR 048, not enforced yet).
- Rejected: a table of its own for the values (a second record of the same change, which could disagree with the first).

## Alternatives considered

- Model the first industry directly: fastest start, rewrite at the second industry.

## Consequences

- More concepts to learn; industry packs relabel them for users.

## How it is enforced or revisited

Each new pack maps onto the model in a table before it is built; anything that does not map is a model change reviewed here.

**Added 27 Nov 2026 (planning step 9, branch lifecycle-variants, lessons lv-1 to lv-4):** variants are chosen
through the closed `applies_when` vocabulary (ADR 011), not by a free CEL expression, so they follow the same
precedence and the same load checks as targeted config.
- A blueprint declares `variants: { by: { <dimension>: <field> }, list: [...] }`. The `by` fields are non-null text
  fields with options, each option a value of its dimension in `targets.yaml`; a new kernel dimension `kind` (the
  type of a record) joins `mode` and the others. Audience and platform describe a request, never a record, and are
  refused in `by`.
- Each entry has an `applies_when` over the `by` dimensions; the most specific match wins. At load, every
  combination of the fields' options finds exactly one entry (no gap, no tie).
- States and commands are the blueprint's (one state list, so lists and metrics span variants); base transitions
  and read-only states hold in every variant; an entry adds its own transitions and read-only states, may change
  the initial state, and may declare its own `derived` status. Every state is reachable in some variant, and no
  entry declares a transition out of a state it never reaches.
- A command moves a state (`from`, `to`), except a module's own step on a blueprint without a lifecycle: a
  `module_only` command with neither `from` nor `to` writes only its `fields` and `set`, with every other check of
  a command (cause, subject, masks, guards, locks, edit, trail). The onboarding step dates are written so (ADR 032).
- The `by` fields are fixed at creation: an update or a command naming one is refused (`field.immutable`). A
  record's variant is chosen from them (or their defaults) on every write; a value no variant fits is 422
  `lifecycle.no_variant`.
- Derived instants (`instants`: a timestamp field plus or minus a declared int config key) are read by derived
  rules and listed in `derived.at`; derived rules also read `related` (the blueprint's relations).
- Not yet: per-variant command lists (no pack needs one; a mode difference in a command is a guard over the fixed
  field), a dead-end check per variant (GD6), variants in `/v1/meta` for the renderer.


**Added 28 Nov 2026 (planning step 8, branch occurrence-parent-child, lessons opc-1 to opc-5):** occurrence
parent/child and cascade rules as declared config.
- A parent occurrence is the same entity with its own kind (`joint`, its own lifecycle variant), never a second
  entity; children point at it (`parent_id`, a `ref`). Its status is derived from its children by the variant's
  derived rules over `related.children`.
- Blueprints declare `cascades` per relation, run by the kernel in the triggering write's unit of work for every
  writer: `command` + `run` (a command on each related record in that command's `from` states, same caller, same
  inputs it declares), `fields` (copied to related records in the `in` states by the update path), `rederive` (the
  record a one-relation points at is derived again now). Related records are read as the kernel; one the caller may
  not change refuses the whole write (`cascade.refused`, no record named). Cascaded writes do not cascade again.
- Not yet: cascades deeper than one level. (The end of a link, GD17 and T7, is built: below.)

**Added 22 Dec 2026 (planning T7, lessons pec-1 to pec-4):** what ending a pair does, and cascades that do not run as
the caller. This narrows the "same caller" and "refuses the whole write" of the section above, which still hold for
every cascade without `run_as`.
- A command's cascade may give fixed `inputs`, narrow its records (`when`, CEL over the related record and `now`) and,
  in place of a `run`, empty nullable fields (`clear`).
- `run_as` names a principal the pack declares; the related writes then run as it, in the same unit of work. The caller
  needs the right to run the command that starts it and no right on the related records: the consequence is the
  pack's decision, not the caller's. It reaches no further than the principal's own policies (`pair_end`:
  policies.d/pair-end.cedar), which the kernel checks on every related record as for any caller; one it may not change
  still refuses the whole write. The caller chooses neither the records nor the values. The trail names the command.
- It is skipped where the tenant has switched off the module of the related entity.
- The events of cascaded writes carry the command they follow (`event.cascade`), so an automation announces the
  command once instead of each record.
- A `when` may read no internal field of the related record (ADR 004).

**Added 22 Dec 2026 (in-person outcomes, lessons sout-1 to sout-4):**
- `rederive` may follow named fields (`on_set`) instead of a change of state, never an internal one.
- A derived status may apply in settled states too, with timer transitions between them: the outcome of an in-person
  session follows its recorded attendance, also when that comes after the end. A cancelled or archived one stays.

**Added 25 Dec 2026 (k-person-rules):** a record rule with `on_set` holds when one of its fields is written, not as a
standing state. `learner.group_of_other_site` is such a rule: a learner joins a group of their own site only, and a
group that moves to another site keeps the learners it has.

**Added 27 Dec 2026 (k-person-history):** a person's activity feed is read, never stored. A blueprint declares which of
its records count as something a person did (`feed`: whose, which values, dated by which timestamp, showing which
fields); the server merges the newest of each from the person's own lists, under their view, and no one else's can be
asked for. A session counts for its main tutor and for the givers on its roster, once each; a joint session counts for
each tutor by their own session within it. A person's status, sign-ins and the changes staff made are not in it: those
are the person history, for staff.
