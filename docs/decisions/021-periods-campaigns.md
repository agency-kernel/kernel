# 021. Periods and campaigns are core concepts

- **Status:** accepted
- **Date:** 2026-11-26

## Context

The feature audit (`docs/feature-gaps.md`) showed that service agencies live in cycles: series stop at the year end,
records are archived per year, renewals and re-enrolments run as campaigns, lists are filtered by year. With no core
concept, each pack would hard-code its own year logic.

## Decision

1. **Period**: effective-dated, inherited down the org tree (an agency can override a region's), typed by the pack
   (school year, term, fiscal year), states planned → open → closing → closed.
2. **Campaign**: bound to a Period, with an audience (CEL over Parties, Memberships, Engagements), open and close
   instants, a reason code when closed early, and a Flow that creates the tasks or invitations.
3. References: Series horizon defaults to the period end; BookingRules can refer to the period; creating a series
   that starts after the period end is refused with the end date in the error; archiving and default list filters use
   the current period.

## Alternatives considered

- Dates in each pack's config: every pack re-implements closing and renewal, and reports cannot compare years.

## Consequences

- Closing a period is a scripted, audited operation (what is frozen, what moves to the next period).

## How it is enforced or revisited

Golden tests: monthly series from the 31st across a period end; renewal campaign closed early; year-over-year report.
