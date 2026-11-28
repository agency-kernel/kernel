# Foundations: staying flexible, not hard-coded

## 1. The core never knows an agency (enforced by automated checks)

| Never in code | Lives instead in |
|---|---|
| Role names | Access (code defines only actions) |
| Status lists | Workflow states in blueprints |
| Agency ids or names | Config |
| UI text, emails, SMS | Translation keys and templates |
| Colours, logos, fonts | Theme tokens per agency |
| Provider SDKs | Their adapter only |
| Time zone, currency, language, country rules | Agency and user settings |
| Business numbers (5 minutes, 3 cancellations) | Blueprint or Flow parameters |

## 2. Missing foundations

- **Universal service-agency model:** Party (person or org, many roles), Relationship (guardian of, assigned to, member
  of, dated), Service, Engagement (one delivery, attendance, outcome), Resource (rooms, equipment, capacity), Schedule
  (availability, recurrence, exceptions, holidays, booking rules), Agreement (packages, credits, contracts, rates),
  Money (invoices, payments, credits, taxes, currency), plus tasks, documents, messages, locations.
  Industry packs (tutoring, home care, training) are bundles of blueprints, roles, flows and documents on this model.
- **One rules language everywhere:** visibility, validation, computed fields, flow conditions, pricing, access
  conditions. Sandboxed, typed against blueprints, testable (CEL is a candidate).
- **Config dependency graph:** flows, documents and roles reference fields and states; Studio shows impact and blocks
  dangerous deletes or renames.
- **Config inheritance:** core → industry pack → network / franchise → agency → branch → team, using overlays.
- **Config lifecycle:** draft → staging → live per agency, promotion, export/import between environments, per-agency
  config tests (forms render, flows simulate, every role can act, no dead-end state), Studio itself governed by Access.
- **Client capability negotiation:** each app version declares supported components and versions; the server sends a
  screen it can render, with fallbacks.
- **Compiled config:** per-agency blueprints, policies and flows compiled into a cached bundle tagged with a version;
  every request records which config version it used.

## 3. Cases to design for

- **People:** one person in several agencies or with several roles; minors, guardians, shared family accounts, consent;
  no email or phone; duplicate merge; leavers keep records but lose access.
- **Time:** per-person time zones, DST, recurring series edits (this / following / all), regional holidays, business
  hours, sessions over midnight, cancellation deadlines.
- **Money:** currencies and taxes, prepaid packs and hour credits, refunds and credit notes, price changes that don't
  rewrite history, legally gapless numbering per country.
- **Data life:** retention per entity, archiving, legal holds, anonymised analytics copies, erasure without breaking invoices.
- **Failure:** provider outage → backup provider; bad config publish limited to one agency with rollback; noisy
  neighbours isolated; read-only degraded mode.
- **Change over time:** field type changes, new workflow states with records in old ones, role splits, module
  retirement, industry pack version upgrades.
- **Scale:** two-person agency and 5,000-user network on the same product (tiers, quotas, dedicated DBs).
- **AI:** assistant drafts blueprints and flows; output passes the same validation and review, never bypasses.

## 4. First steps

1. Write the universal service-agency model.
2. Pick the single rules language.
3. Build the config dependency graph and the no-hard-coding checks into core v1.
4. Design config inheritance before the first industry pack.
5. Add app version negotiation before the first mobile release.
