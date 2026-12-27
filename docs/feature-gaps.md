# Feature gaps: what an existing agency product needs that the design must cover

Source: a read-only audit (26 Nov 2026) of the black-box test suite of an existing product of the target kind
(tutoring and support programmes, mobile + web): about 140 behaviours and edge cases in 14 domains, checked
against the ADRs. Only the generic result is kept here. Status per item: COVERED, AWKWARD (possible, no clean
place in the design), PLANNED (an accepted design, being built) or GAP (not supported).

## 1. Gap check against the new platform

Mechanism shorthand: **DM** domain model (ADR 018), **BP** blueprint entity/state machine/fields, **CEL** rules
(ADR 015), **Cedar** access + relationships (ADR 004/005), **Flow** Restate durable workflow (ADR 008), **Port**
capability port (ADR 010), **Plugin** WASM (ADR 009), **UI** server-driven blocks (ADR 012), **Sync** offline (ADR 016),
**Trail** event history, **Overlay** config inheritance (ADR 011), **Analytics** DuckDB copy (ADR 013).

### 1.1 Identity and accounts
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 1 | Email+password, phone+SMS code, social sign-in | COVERED | Identity provider (ADR 006) |
| 2 | Account separate from person; one person, several roles | COVERED | Account/Party/Membership (DM) |
| 3 | Child with no account, parent acts for child | COVERED | Party without Account + Relationship with legal authority (DM §5) |
| 4 | **Child space on a shared device opened with a child code; parent dashboard behind a parent code** | GAP | No notion of a sub-session or profile switch inside one login, no server-side step-up secret with attempt limits. |
| 5 | Guest video link without account, 2 h, one session | AWKWARD | No guest/capability principal in Cedar or identity; needs a signed, scoped, short-lived token type |
| 6 | Invitation by email or phone, 14-day link, regenerate | AWKWARD | Identity provider can invite; expiry and re-send as a Flow; no ADR on invitation lifecycle or on SMS-only invitees |
| 7 | Email-verified flag synced from identity provider | COVERED | ContactPoint verified flag + IdP events |
| 8 | Phone normalisation, prefix-only refused, phone uniqueness | COVERED | ContactPoint + CEL validation |
| 9 | Minimum age, conditional date of birth per programme | COVERED | CEL validation, overlays per programme (see 1.10 for programme) |
| 10 | Self-deletion, deactivation keeps history, reactivation does not restore future items | PLANNED | Membership end-dating; self-deletion is ADR 048, not built yet; Flow on reactivation |
| 11 | Secrets removed from URLs and telemetry | AWKWARD | Not stated; belongs in fitness functions (ADR 014) |
| 12 | Logout revokes tokens and caches | COVERED | "Revocation that sticks" (gaps list) |

### 1.2 Onboarding, recruitment, documents
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 13 | Ordered step hub, steps differ per programme | COVERED | BP state machine + forms + Overlay |
| 14 | Step unlocked by attendance at a meeting | COVERED | Flow on Participation event updates the file |
| 15 | Track locked once file started | COVERED | CEL guard on transition |
| 16 | Conditional required fields | COVERED | CEL validation |
| 17 | **Derived lifecycle with precedence (pre-registered / to validate / to reassign, disjoint)** | AWKWARD | State machines are transition-based; a status computed from several records with precedence has no first-class place |
| 18 | Contract/charter signature, re-signature after data change | COVERED | Document with signatures + Flow trigger; frozen copy (DM principle 6) |
| 19 | **Assisted onboarding: staff fill steps for a person, but personal acceptances only by the person** | AWKWARD | No "act on behalf" mode recording both actor and subject, and no rule "this command requires principal = subject" |
| 20 | Background check: PDF only, 10 MB, replace on re-upload | PLANNED | `file` field and files port (ADR 031): types by content, size limits, replace in one unit of work; no scan yet |
| 21 | **OCR suggestions on uploaded documents, never auto-validated** | GAP | No extraction/OCR capability port |
| 22 | Validation by staff in scope, never by the subject, four-eyes | COVERED | Cedar (principal ≠ resource subject, site scope) |
| 23 | Qualification with evidence and expiry | COVERED | Qualification (DM) |
| 24 | External training platform: access link per programme, certificate completes journey | AWKWARD | No learning/training port; certificate as Qualification evidence works, the launch/SSO and completion feedback do not have a port |
| 25 | Reminders +24 h / +96 h, cancelled when the step is done | COVERED | Flow with timers + "unless" (architecture) |
| 26 | Commitment start/end as one source shown in two places | COVERED | Effective-dated Membership/Engagement |

### 1.3 Family and minors
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 27 | Parent sees only own children's sessions, reports, dashboards | COVERED | Cedar + Relationship slices, list filter by residual (ADR 004/005) |
| 28 | Reduced report fields for parent; student name hidden from tutor's contact card | COVERED | Field visibility from the same Cedar decision |
| 29 | **"Contact not shared" per audience (parent decides what the tutor sees)** | AWKWARD | Consent is per channel on ContactPoint, not per audience/visibility |
| 30 | **One seat per family in a group meeting, booked by any family member, conflict shows who booked** | AWKWARD | Capacity counts Participations; no household-level capacity unit |
| 31 | Children of one family extended together | COVERED | Data + Flow |

### 1.4 Pairing, matching, assignment
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 32 | Pair = long-running relation tutor ↔ student, history, manager | COVERED | Engagement + Trail |
| 33 | Pair created implicitly by the first session | COVERED | Flow on occurrence.created |
| 34 | **Derived pair status (active only if a future session exists)** | AWKWARD | Same derived-state issue as #17 |
| 35 | Dissociation: future cancelled, past kept, emails, capacity released, student reassignable | COVERED | Engagement transition + Flow |
| 36 | Manager reassignment, later one-off sessions follow it | AWKWARD | DM says occurrences inherit from the engagement, but not whether by reference or copied; the source bug is exactly this |
| 37 | **Matching: compatibility on level, subject, slot, gender, programme; ranking; matched/partial/unmatched dashboards; remaining capacity** | GAP | No matching/candidate engine (constraints + scoring + proposals); Location zones mentioned only for travel |
| 38 | On-site assignment: ranked wishes (≤ 3), retain → validate/refuse, others to reassign, counter, direct assign | COVERED | BP entity (proposal) + state machine + Cedar per site |
| 39 | Auto-proposal of pairs inside a group (draft, nothing saved until confirm) | GAP | Same missing engine as #37 |

### 1.5 Time, scheduling and recurrence
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 40 | Weekly, bi-weekly, monthly (31st → last day), daily, yearly, custom dates, count, until | COVERED | Series = RRULE + exceptions (DM) |
| 41 | A/B week alternation, several weekdays combined | AWKWARD | One RRULE cannot express combined A/B patterns; needs several rules per series or RDATE sets |
| 42 | Edit scope this / this and following / all; earlier ones untouched | COVERED | Series overrides + split (DM §5) |
| 43 | DST: wall time kept; viewer-local display with agency-zone label | COVERED | UTC + IANA zone per occurrence (DM §5) |
| 44 | Holidays and regional holiday zones exclude generation; per-event opt-in | COVERED | Calendar per region down the org tree + BookingRule |
| 45 | **Series horizon bounded by school-year end and provider commitment end** | AWKWARD | Series horizon is not tied to other entities; no school-year concept (see #46) |
| 46 | **School year as a first-class period: series cap, "starts after year end" error, close/archive, renewals, filters by year** | GAP | No Period/Term/Cycle concept; Calendar covers holidays only, Agreement validity is per agreement |
| 47 | Extension adds only missing future occurrences, idempotent under concurrent saves | AWKWARD | Idempotency keys exist (ADR 003/008); no stated uniqueness key (series id + original start) for regeneration |
| 48 | Overlap checks tutor/student, adjacent allowed, freed on cancel; room capacity | COVERED | Availability, BookingRule, Resource capacity |
| 49 | Commitment start in future hides provider and blocks sessions before it | COVERED | Effective-dated Membership + BookingRule |
| 50 | **Parent occurrence with one child occurrence per provider; cancel parent cascades; one report with a section per provider** | AWKWARD | DM has one Occurrence with many Participations; no occurrence hierarchy or per-provider segments |
| 51 | Bulk/background creation with job status | AWKWARD | "Long work runs as jobs" (topology) but no job entity, status API or progress for users |
| 52 | Reschedule history with reasons, banner | COVERED | Trail + occurrence fields |
| 53 | Cancel allowed until end time; roster frozen after cancel; writes refused after cancel | COVERED | CEL guards + BookingRule cancellation deadline |
| 54 | Field events with unregistered free-text participants | AWKWARD | Participation requires a Party; no anonymous attendee or head-count |

### 1.6 Delivery: video, presence, reports
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 55 | Video port with role-scoped tokens (animator vs participant), screen share only for animator | COVERED | Port (ADR 010) with optional extensions |
| 56 | Join window (15 min before), animator earlier | COVERED | CEL time condition on command |
| 57 | Presence from first video connection, durations per participant | COVERED | Provider webhooks normalised to events → Participation (ADR 010 + Evidence port) |
| 58 | **Status computed from attendance and clock (absent kinds, "participants absent", done only if animator and participant connected)** | AWKWARD | Derived-state issue (#17) plus timers to materialise it at end time |
| 59 | H+5 alert to the present member, removed on arrival; email + SMS to absent side, one per channel | COVERED | Flow with wall-clock timer, idempotent sends (ADR 008) |
| 60 | Attendance edit windows by role (retroactive 7 days, tutor only during session, teacher own only) | COVERED | Cedar with time context + CEL |
| 61 | Offline attendance queue, 5xx retry, 400 drop, rejected write does not block | COVERED | ADR 016 (server decides for attendance) |
| 62 | Report states, validated read-only, writer must be participant, no duplicate on second save | COVERED | BP + Cedar + freezing |
| 63 | Report exists only after the session started | COVERED | Flow creates Report on state change |
| 64 | Retiring enumeration values while old records stay readable | COVERED | "New workflow states with records in old ones" (foundations) + immutable ids |
| 65 | Student rating of a session, low-rating alert | COVERED | Report/child table + Flow |
| 66 | **AI assistant per session, report draft from audio recording** | GAP | AI is only for authoring config; no transcription/LLM capability port with per-record scope and refusal rules |

### 1.7 Notifications and integrations
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 67 | Exactly-once notifications, replay sends nothing, exact recipients relative to the record | COVERED | Flow recipients + idempotency key per step/recipient/channel |
| 68 | **In-app inbox: per-module tabs, unread counter, read on open, deep link, per programme** | AWKWARD | "In-app" is a channel, but there is no inbox entity with read state, grouping and counters |
| 69 | Per-template on/off switches | COVERED | Flow config per tenant |
| 70 | Threshold alerts "2 consecutive or 4 of last 8" | AWKWARD | Flows match single events; windowed aggregates over history are not expressible in CEL as designed |
| 71 | Scheduled report generation per frequency for each staff member of a site | COVERED | Flow with wall-clock timers + recipients from relationships |
| 72 | **CRM as system of record for contacts and as mail sender** | AWKWARD | Messaging port covers sending; no CRM sync port (contacts, lifecycle stages, opt-outs) |
| 73 | Non-production must never mail or text real people | GAP | No per-environment delivery sandbox or recipient allow-list in the ports |
| 74 | External calendar sync one-way, statuses, disconnect, replace on move, no DST duplicates | COVERED | Calendar port; needs stable external event ids (note) |
| 75 | External LMS / SSO links per class | COVERED | Link action on tenant allow-list (UI 2.9) or plugin |

### 1.8 Organisation, reference data, lists, exports, dashboards
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 76 | Sites with prospection status gating students and sessions | COVERED | OrgUnit + BP state + CEL guard |
| 77 | Rooms and classes with capacity | COVERED | Resource |
| 78 | Geographic scope (department) | COVERED | Location zones + Cedar attributes |
| 79 | Reference catalogues (levels flagged per programme, subjects, types) | COVERED | BP entities + overlays |
| 80 | **Import with template, dry-run validation per line, CSV and spreadsheet** | AWKWARD | Listed as "needed for the first agency" in the gaps review, no ADR |
| 81 | **Exports: row count = filtered list, rights per role, heavy exports must not hurt the API** | AWKWARD | Read replica for exports exists (topology); no export-as-query rule or async export job |
| 82 | Bulk edit / bulk invite | AWKWARD | Same gaps-list item |
| 83 | Filters persistent across pagination and navigation | COVERED | UI query args (UI 2.4) |
| 84 | KPI tiles per role, scope-limited, totals equal lists, period comparisons | COVERED | Tile blocks on typed queries + Cedar residual (UI 2.7) |
| 85 | History per user with actor attribution | COVERED | Trail (who, before/after, policy decision) |
| 86 | Archive guards across related records (dissociate first; child blocked while parent archived) | AWKWARD | CEL can check related records only if functions exist; no declared cascade rules on Relationship types |
| 87 | Internal comments on files | COVERED | Conversation per record |
| 88 | Tutorials and help per role × programme | COVERED | BP content + Cedar audience |
| 89 | Gamification points and leaderboard | COVERED | Ledger (DM principle 5) + Analytics |
| 90 | Renewal campaign for the next year (open/closed, eligibility reason) | GAP | No campaign/period concept (see #46) |

### 1.9 Access and programmes
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 91 | Scope kinds: unrestricted, programme, site, department, assignment, managed-by | COVERED | Cedar + org tree closure + relationships |
| 92 | Same-role IDOR (parent A on family B, tutor on another pair) | COVERED | Cedar on every route; tests generated cross-tenant only (ADR 014) |
| 93 | Route checks, list filters, field visibility and menus from one decision | COVERED | ADR 004 (this would have prevented ~15 source bugs) |
| 94 | **Two programmes in one tenant with different roles, steps, statuses, KPIs, bells; staff switch context** | AWKWARD | Overlay chain is core → pack → network → agency → branch → team; a programme (line of service) cuts across sites and is not on that chain; no in-app context switch |
| 95 | Product decisions that override code-level access (documented, tested) | COVERED | Roles as tenant data + policy tests |
| 96 | Rate-limit responses must not empty the UI (retry) | COVERED | Kernel retries, client capability fallbacks |

### 1.10 Data life and testability
| # | Feature / edge case | Status | How, or what is missing |
|---|---|---|---|
| 97 | Nothing deleted for meetings (cancel = purge); soft delete for events | COVERED | Retention per entity (foundations) |
| 98 | Retention, erasure, legal hold per entity | PLANNED | Erasure is ADR 048; retention uses the same queue (row k-record-retention); no legal hold yet |
| 99 | **Control of time in tests (reminders, H+5, end-of-session) and of channels** | GAP | No clock injection or timer fast-forward per tenant in non-prod; the source suite leaves these journeys untested |
| 100 | Scenario seeding (ready tutor, family with child, pair with report) fast and isolated | GAP | Golden tenants exist (ADR 014), but no seed/fixture API or scenario recipes |

### 1.11 Counts

| Status | Count |
|---|---|
| COVERED | 64 |
| AWKWARD | 26 |
| GAP | 10 |
| **Total checked** | **100** |

GAP items: #4 shared-device child profile with step-up code, #21 OCR/extraction port, #37 matching engine, #39 group
auto-proposal, #46 school year / period, #66 AI/transcription port, #73 non-prod delivery sandbox, #90 renewal
campaigns, #99 test clock control, #100 scenario seeding (#46 and #90 share one root cause: no period concept).

---

## 2. Recommendations

### 2.1 Top 10 design additions or changes

1. **Period and campaign concept (new ADR, amend 018).** Add `Period` (school/fiscal year, term) as an effective-dated,
   org-tree-inherited entity with states (planned, open, closing, closed) and `Campaign` (renewal, enrolment) bound to a
   period. Series horizons, booking rules, archiving, list filters and renewal eligibility reference the period.
   Evidence: series capped at year end with an explicit "starts after year end" error; year close/archive; renewal
   campaign open/closed with a reason code; pair filter by school year; collective-meeting recurrence capped at year end.
2. **Derived (computed) status as a first-class blueprint feature (amend 018 and 015, new section in 008).** A status
   computed by CEL over the record, its participations and the clock, with precedence order; materialised by Restate
   timers at known instants (start, start+N, end) so lists and filters stay indexable. Evidence: session final status
   from presence, meeting "done" only if animator and participant connected, pair "active" only with a future session,
   on-site volunteer tabs with precedence. Without it these become hand-written jobs per pack.
3. **Matching and proposal engine (new module + ADR).** Candidate query from CEL constraints (level, subject, slot,
   gender, programme, zone, qualification, capacity), scoring/ranking rules, proposals with accept/refuse workflow,
   capacity ledger. Same engine for group auto-proposals (drafts not saved until confirmed). Evidence: matching
   dashboards, compatibility tests per criterion, ranking order, remaining capacity, group proposals.
4. **Delegated profile sessions and step-up secrets (amend 006 and 004).** A signed-in account opens a scoped session
   for a related Party (child) on a shared device, protected by a server-verified PIN with attempt limits and lockout;
   Cedar sees both the account and the acting-for Party. Add a guest principal type: short-lived, signed, scoped to one
   record (video room). Evidence: family/child codes checked client-side with no limit; guest video links.
5. **"Act on behalf" with subject-only commands (amend 004).** Record actor and subject on every command; commands can
   be marked `subject_only` (signatures, sworn statements, consent) so assisted flows can never perform them. Evidence:
   staff "accompany" a prospect but must not sign the contract; history entries without an actor.
6. **Occurrence hierarchy and anonymous attendees (amend 018).** Allow an Occurrence to have child occurrences
   (per-provider segments) with cascade rules on cancel/edit, and a report with per-provider sections; allow a
   Participation without a Party (free-text name or head-count) for open events. Evidence: parent/child sessions,
   whole-class sessions with two providers, field events with unregistered participants.
7. **Household/group capacity unit (amend 018).** Capacity rules counted per Party, per household (organisation Party
   or Relationship group) or per agreement; conflicts return who holds the seat. Evidence: one seat per family, booked
   by parent, child view or student; simultaneous bookings by one family.
8. **Notification inbox and aggregate triggers (amend 008, new kernel service).** An inbox entity (per recipient,
   module, read state, deep link, counters, per context) beside external channels; CEL history functions or declared
   rolling counters for windowed conditions ("2 consecutive", "4 of last 8"); per-environment delivery sandbox with
   recipient allow-lists in every messaging/SMS/CRM adapter. Evidence: per-module bell tabs and counters, threshold
   alerts, test addresses never mailed.
9. **New capability ports (amend 010): Extraction (OCR), AI assist/transcription, CRM sync, Learning platform.** Each
   with conformance tests and the rule that outputs are suggestions written to a draft, never a validation. Evidence:
   OCR on background checks, AI assistant and report drafting from audio, CRM-based mailer and contact sync, external
   training launch and certificate feedback.
10. **Testability as an architecture rule (amend 014, new ADR).** Non-prod tenants get a controllable clock (offset and
    fast-forward of Restate timers), channel capture instead of delivery, a scenario seeding API that builds records
    through the same commands (ready provider, family with child, pair with series, meeting in progress), and generated
    intra-tenant scope tests (same role, other relationship) beside the cross-tenant ones. Evidence: reminder and
    absence journeys left `fixme` for lack of clock control; dev-only shortcut endpoints; 30 s seeds; ~15 scope bugs
    caught only by hand-written probes.

Also worth an ADR (next tier): import/export/bulk as commands over typed queries with dry-run and async jobs (#80–82);
programme / line of service as an overlay and scope dimension with a UI context switch (#94); occurrence regeneration
uniqueness key (series + original start) (#47); consent per audience on contact points (#29); retention schema per
entity (#98); declared cascade rules on relationship types (#86); multi-rule series for A/B weeks (#41).

### 2.2 Ten hard edge cases for the test plan

1. **DST + far-away viewer:** a weekly 17:00 series in the agency zone spanning the autumn change, created on a device in
   a zone 8 h ahead: every occurrence stays 17:00 agency time, one calendar entry each, external calendar sync shows no
   duplicate after a "this and following" move from the 3rd occurrence.
2. **Extension race:** two simultaneous saves of the same new provider commitment end for three pairs, one of them with
   siblings, with one occurrence already moved and one cancelled: exactly the missing future occurrences are added,
   capped at the period end, moved/cancelled ones kept, each family sees only its child.
3. **Monthly on the 31st across a period end:** series starting on the 31st with monthly cadence: last day of short
   months, none on holidays, none after the period end, and creation starting after the period end refused with the
   end date in the error.
4. **Derived status at the boundary:** a one-to-one video session where the provider joins at start+4:59, the beneficiary
   never joins, the session is cancelled at start+5:01: no absence alert, no SMS, final status "cancelled", no report
   created, no report reminder.
5. **Household seat race:** parent and child view book the last seat of a family meeting at the same instant, 1 s before
   the registration close (T−10 min): one seat, the other gets a conflict naming who booked; capacity lowered below
   registered is refused.
6. **Shared-device child profile:** wrong child PIN 5 times locks the child profile (server-side), the parent session is
   unaffected; a child profile cannot read a sibling's records by id; closing the child profile requires the parent PIN
   again.
7. **Dissociation cascade:** dissociate a pair with past reports, an in-progress session and a future series: past
   records keep the beneficiary's frozen name, the in-progress session follows the defined rule, future occurrences
   cancelled with one notification per party, beneficiary becomes assignable, provider capacity released; re-pairing the
   same two restores visibility of history.
8. **Offline attendance against a server change:** attendance marked offline for a group session that was cancelled on
   the server meanwhile, followed by 10 other offline writes and a 503: the cancelled one is refused with a clear message
   and dropped, the rest replay in order without duplicates.
9. **Assisted onboarding boundary:** staff completes every step for a prospect; contract signature, sworn statement and
   own background-check decision are refused for staff and for the subject respectively; history shows actor and
   subject for every step.
10. **Threshold alert with reschedules:** provider cancels 1, reschedules 1 (not a cancel), cancels 2 in a row, then a
    replayed cancel event arrives: exactly one alert to the provider and one to the pair's referent, nothing to the
    family, and the "4 of last 8" rule counts only that pair's history.
