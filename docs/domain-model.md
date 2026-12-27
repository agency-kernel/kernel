# Universal service-agency model

Status: **draft v1**, for review. It is the foundation the core is built on: if the core only knows "tutoring
sessions", the second kind of agency breaks it. The core knows only the generic concepts below. Industry words
("séance", "visit", "course") are labels supplied by industry packs.

## 1. Principles

1. **Generic in the core, specific in packs.** The core's names are neutral (`Occurrence`, not `Lesson`). Packs relabel,
   add fields through blueprints, and add states, roles and flows.
2. **Payer, beneficiary and requester are different parties.** A child receives the lesson, a parent books it, a city
   pays for it. Never model "the client" as one field.
3. **Accounts are not people.** A login (identity) is global; a person record (Party) lives inside one agency. One person
   can work for two agencies, and a child can be a Party with no login at all.
4. **Everything that changes over time is effective-dated.** Rates, assignments, relationships and roles carry
   `valid_from` and `valid_to`, so the past stays true after a change.
5. **Ledgers, not counters.** Hour credits, balances and quotas are entries in a ledger, never a number that gets
   overwritten. Balances are computed, every change is explained.
6. **Freeze what was agreed.** Invoices, signed documents and completed reports copy the values they used (price,
   duration, names), so later edits don't rewrite history.
7. **Every entity is tenant-scoped, has an immutable id, a blueprint-driven state machine and a history.**

## 2. Concepts

### People and organisations

| Concept | What it is | Key rules |
|---|---|---|
| **Account** | A global login (identity provider user) | Optional. Linked to zero or more Parties, one per agency. |
| **Party** | A person or organisation known to one agency | Kind: person or organisation. Many contact points. May have no account (a child, a company). |
| **ContactPoint** | Email, phone, address, messaging handle | Several per Party, each with verified flag, purpose (billing, emergency) and consent per channel. |
| **OrgUnit** | A node in the agency's tree: network → agency → region → site → team | Closure table for fast "everything under X" queries. |
| **Membership** | A Party's role in an OrgUnit | Effective-dated. Many per Party (tutor in site A, coordinator in site B). Feeds Access. |
| **Relationship** | A typed, directed, dated link between two Parties | Types from the pack: guardian of, emergency contact, assigned to, manager of, referred by. Attributes such as "has legal authority". |
| **Qualification** | A skill, certification or check a Party holds | Has evidence and an expiry date. Expiry fires events (flows can warn or block assignment). |

### What is sold and agreed

| Concept | What it is | Key rules |
|---|---|---|
| **Service** | An item in the catalogue | Default duration, delivery modes (on site, remote, hybrid), required qualifications, capacity (1:1 or group), rate card. |
| **RateCard** | Price rules | Effective-dated. Rules by service, time of day, weekday, mode, provider level, distance, urgency. |
| **Agreement** | What was agreed between parties | Roles: beneficiary(ies), requester, payer(s) with split (60 % parent, 40 % city), provider side. Contains entitlements (packs of hours, sessions per week), validity, cancellation policy, funding source. |
| **Entitlement ledger** | Credits granted and consumed | Entries: granted, consumed (by an Occurrence), refunded, expired, adjusted (with reason). Balance = sum. |

### Delivering the service

| Concept | What it is | Key rules |
|---|---|---|
| **Engagement** | A long-running delivery relationship: an enrolment, a care plan, a course cohort | Links beneficiaries, service, agreement, assigned providers, goals. Contains occurrences. |
| **Goal** | What the engagement aims for | Progress recorded in reports. Optional per pack. |
| **Occurrence** | One delivery: a lesson, a visit, a shift, a class | Time window, location or remote room, participants with roles, state machine, outcome. Can belong to a Series. |
| **Participation** | One participant in one occurrence | Role (provider, beneficiary, observer, substitute), expected or not, attendance (joined, left, present, late, absent, excused), evidence (check-in time, location, signature). |
| **Report** | Structured record of what happened | Form from the blueprint (notes, progress, care tasks done). Can require sign-off. Frozen when signed. |
| **WorkLog** | Time a provider spent | Delivery time, travel time, mileage, preparation. Feeds payroll or payouts. |

### Time

| Concept | What it is | Key rules |
|---|---|---|
| **Series** | A recurring set of occurrences | RRULE + exceptions + per-occurrence overrides. Edits apply to this one, this and following, or all. |
| **Availability** | When a Party or Resource can work | Recurring windows, exceptions, time zone. |
| **Calendar** | Holidays and business hours | Per region or agency, inherited down the org tree. |
| **BookingRule** | Constraints on scheduling | Minimum notice, cancellation deadline, max per day or week, buffers, travel time, rest time between shifts. |

### Resources, money, work and records

| Concept | What it is | Key rules |
|---|---|---|
| **Resource** | Room, equipment, vehicle, virtual room | Capacity, availability, bookings. |
| **Location** | Address or zone | Geo point, zone membership (for travel and matching). |
| **Charge** | A billable line produced by an event (an occurrence done, a late cancellation, a no-show) | Rule-based from rate card and policy. Frozen copy of the price. |
| **Invoice** | Charges billed to one payer | Gapless number per series, frozen lines, taxes, currency. Credit notes instead of edits. |
| **Payment** | Money received or refunded | Provider adapter (Stripe, transfer, third-party payer). Allocated to invoices. |
| **Payout** | Money owed to providers | From WorkLogs and rates. Optional per pack. |
| **Task** | Something someone must do | Assignee, due date, linked to any record, created by people or flows. |
| **Document** | A file or a generated document | Template, version, signatures, retention. |
| **Conversation** | Messages about a record | Thread per record or between parties; channel messages logged. |
| **Event (Trail)** | Every change and action | Who, what, when, before/after, policy decision. |

## 3. Diagram

```mermaid
erDiagram
  ACCOUNT ||--o{ PARTY : "logs in as"
  PARTY ||--o{ CONTACT_POINT : has
  PARTY ||--o{ MEMBERSHIP : holds
  ORG_UNIT ||--o{ MEMBERSHIP : in
  ORG_UNIT ||--o{ ORG_UNIT : parent
  PARTY ||--o{ RELATIONSHIP : from
  PARTY ||--o{ QUALIFICATION : holds
  SERVICE ||--o{ AGREEMENT : "agreed for"
  AGREEMENT ||--o{ AGREEMENT_PARTY : "beneficiary / payer / requester"
  PARTY ||--o{ AGREEMENT_PARTY : plays
  AGREEMENT ||--o{ LEDGER_ENTRY : credits
  AGREEMENT ||--o{ ENGAGEMENT : covers
  ENGAGEMENT ||--o{ OCCURRENCE : contains
  SERIES ||--o{ OCCURRENCE : generates
  OCCURRENCE ||--o{ PARTICIPATION : has
  PARTY ||--o{ PARTICIPATION : attends
  OCCURRENCE ||--o| REPORT : records
  OCCURRENCE ||--o{ CHARGE : produces
  OCCURRENCE ||--o{ LEDGER_ENTRY : consumes
  CHARGE }o--|| INVOICE : "billed on"
  INVOICE ||--o{ PAYMENT : "paid by"
  PARTY ||--o{ WORK_LOG : logs
  RESOURCE ||--o{ OCCURRENCE : "booked for"
```

## 4. Mapping three industries

| Core concept | Tutoring | Home care | Training |
|---|---|---|---|
| Party | Student, parent, tutor, school | Care recipient, family, caregiver, funder | Learner, employer, trainer |
| Relationship | Parent → child (legal authority) | Family member → recipient, case manager → recipient | Employer → learner |
| Qualification | Subject levels, background check | Care certification, first aid, driving licence | Trainer accreditation |
| Service | One-to-one lesson, group class | Personal care visit, night shift | Course module, workshop |
| Agreement | Pack of 20 h paid by parent, or funded by a programme | Care plan funded by insurer + family top-up | Training contract funded by employer |
| Engagement | Enrolment of a student with a tutor | Care plan for a recipient | Learner in a cohort |
| Occurrence | Lesson (remote or on site) | Visit with check-in and check-out | Class session |
| Participation | Tutor, student, parent observer | Caregiver, recipient, substitute caregiver | Trainer, each learner |
| Report | Lesson report, progress on goals | Care tasks done, observations, incident | Attendance sheet, assessment |
| BookingRule | Cancel 24 h before, max 3 a week | Travel time between visits, rest time | Minimum learners to run |
| Charge | Lesson delivered, late cancellation | Visit hours, mileage, weekend rate | Per learner per module |
| Payout | Tutor paid per lesson | Caregiver paid per hour + travel | Trainer day rate |

## 5. Hard cases the model must handle

| Case | How the model handles it |
|---|---|
| Payer is not the beneficiary | Agreement roles: beneficiary, requester, payer(s) with split percentages. |
| Minor with no account, parent books | Child is a Party with no Account; parent's Relationship has legal authority; Access uses it. |
| One person in two agencies | One Account, two Parties (one per tenant). Each agency sees only its own Party. |
| Person with several roles in one agency | Several Memberships with different OrgUnits and dates. |
| Substitute provider for one occurrence | Participation with role substitute; original provider excused. Access grants temporary scope through the Participation. |
| Group session, partial attendance | One Occurrence, many Participations each with its own attendance and charge rule. |
| No-show or late cancellation | Policy on the Agreement turns the event into a Charge and/or a ledger consumption. |
| Hour credits expire | Expiry is a ledger entry created by a flow, with a reason, reversible by an adjustment. |
| Price changes mid-agreement | RateCard is effective-dated; Charges freeze the price used. |
| Edit a recurring series | Series with overrides; "this", "this and following" (split the series), "all". |
| Session crosses midnight or time zones | Store instants in UTC plus the IANA zone of the occurrence; display per viewer. |
| Caregiver certification expires | Qualification expiry event; BookingRule blocks new assignments; flow warns coordinator. |
| Duplicate people | Merge creates a redirect from the old id, moves links, keeps history. |
| Staff member leaves | Memberships end-dated; Account access removed; records and reports keep the frozen names. |
| Erasure request | Personal fields anonymised; invoices keep legally required data; each blueprint says what goes ([ADR 048](decisions/048-erase-a-person.md)). |

## 6. What is configurable per pack or agency

- Labels and translations of every concept, field and state.
- Extra fields on any concept (blueprint overlays), including child tables.
- State machines (states, transitions, who can move them, SLAs per state).
- Relationship types, participation roles, qualification types.
- Rate rules, booking rules, cancellation policies.
- Report forms and sign-off rules.
- Which concepts are switched on (Payout, Goals and Resources are optional).

Not configurable: the concepts themselves, their ids, tenant scoping, the ledger and freezing rules. That is what keeps
packs compatible with core upgrades.

## 7. Decisions on the draft's open questions (26 Nov 2026)

1. **Engagement is optional.** An Occurrence may stand alone (one-off booking). When an Engagement exists, the
   Occurrence links to it and inherits its agreement and providers.
2. **Payouts are a module, off by default.** WorkLogs stay in the core (time is needed for reports and billing);
   turning provider pay into money is the Payout module, switched on per agency.
3. **Visit evidence is a capability port** (`Evidence`: check-in/out with location, signature, photo), with adapters.
   The core only stores the normalized result on the Participation.
4. **Group billing: one Charge per participant**, grouped per payer on the invoice. Splits and family discounts are
   rate rules, not special cases.
5. **Third-party funders sit behind a `Claims` port**, one adapter per funder format. Claims are produced from frozen
   Charges, so a rejected claim never changes the delivery record.

## 8. Additions after the feature audit (26 Nov 2026)

From `docs/feature-gaps.md` (about 140 behaviours of an existing product of the target kind).

| Concept / rule | What it is | Why |
|---|---|---|
| **Period** | School, fiscal or contract year, or term. Effective-dated, inherited down the org tree, states planned → open → closing → closed. | Series end at the period end; archiving, list filters and renewal eligibility refer to it (ADR 021). |
| **Campaign** | A time-boxed drive bound to a Period: renewal, enrolment, re-registration. Open/closed with a reason code. | Renewals per year; who must act and by when (ADR 021). |
| **Derived status** | A status computed by CEL over the record, its participations and the clock, with a precedence order, written to the record by timers at known instants. | "Done only if both joined", "active only with a future occurrence"; lists stay indexable (ADR 008, 015). |
| **Proposal** | A suggested assignment (provider ↔ beneficiary, group members) with score, reasons, accept/refuse and expiry. Capacity is a ledger. | Matching and group drafts (ADR 022). |
| **Actor and subject** | Every command records who acted and for whom. Some commands are `subject_only` (signature, sworn statement, consent). | Assisted flows may fill steps, never sign (ADR 004). |
| **Profile session** | Inside one login, a scoped session for a related Party (a child on a shared device), opened with a server-checked PIN with attempt limits. | Child space; Cedar sees account and acting-for Party (ADR 004, 006). |
| **Guest principal** | Short-lived, signed, scoped to one record (a video room). Built for one case: a guest's join to a session's call by a guest link; it reads and writes no record (ADR 018, 26 Dec). | Guest links without accounts (ADR 004). |
| **Occurrence parent/child** | An Occurrence may have child occurrences (one per provider segment) with cascade rules on cancel and edit; the Report has a section per provider. | Whole-class or parent sessions with several providers. |
| **Anonymous participation** | A Participation without a Party: free-text name or head-count. | Open events, field visits. |
| **Capacity unit** | Capacity counted per Party, per household (Relationship group) or per Agreement; a conflict says who holds the seat. | One seat per family. |
| **Cascade rules** | Declared on relationship types: what happens to future occurrences, access and capacity when a link ends. | Ending a pairing with past reports and a future series. |
| **Regeneration key** | (series id, original start) is unique: regenerating a series never duplicates a moved or cancelled occurrence. | Extending commitments safely. |
| **Inbox item** | Per recipient, module, read state, deep link, counters. | In-app notifications beside external channels (ADR 008). |
