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
4. **Holidays**: a period of kind `holiday` closes its days for the units below its own, in its zone (a site's profile
   says which zone it is in; a holiday without one is for all), each year when it recurs. They add to the setting
   `calendar.closed_days`, for series and single sessions alike, and are read as the declared principal `calendar`.
   Sessions already planned stay: a holiday entered later cancels nothing.
   Not covered: the `move` command on one session (`/v1/commands/occurrences/{id}/move`) looks at no closed day, neither
   the setting's nor a holiday's: a command's guards read the record only. An edit of a series' session does.
   A tenant that published its own policy set must publish again to get the principal's rules (`calendar-*`): until
   then planning in a range with a holiday is refused.

## Alternatives considered

- Dates in each pack's config: every pack re-implements closing and renewal, and reports cannot compare years.

## Consequences

- Closing a period is a scripted, audited operation (what is frozen, what moves to the next period).

## How it is enforced or revisited

Golden tests: monthly series from the 31st across a period end; renewal campaign closed early; year-over-year report.
