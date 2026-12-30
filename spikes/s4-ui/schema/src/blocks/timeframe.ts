// `timeframe@1` (f-stats-period): one period for a whole dashboard. Count tiles, charts and lists of any entity follow
// it, each on its own date field; the period is in the address (the node's id), so a link, back and reload keep it.
// The kernel turns a span into local days in the tenant's zone (docs/filters.md, `relative`); a tile with
// `compare: previous` also reads the span one period back (`back`) and shows the change.
import { z } from 'zod';
import { Label, NodeId } from '../common.ts';
import { SEGMENTED_MAX_OPTIONS } from './segmented.ts';

/** Calendar spans: a tile can compare each with the one before it. */
export const TIMEFRAME_CALENDAR_SPANS = ['today', 'this_week', 'this_month', 'last_3_months', 'this_year'] as const;
/** The agency's own calendar, for a pack that declares one (docs/filters.md): no previous period to compare. */
export const TIMEFRAME_AGENCY_SPANS = ['this_term', 'this_school_year'] as const;
/** The choice that narrows nothing (every record). */
export const TIMEFRAME_ALL = 'all';
/** A choice: a calendar span, a counted one (`last_days` / `next_days` with `n`: no previous period to compare), or all. */
export const TimeframeSpan = z.union([
  z.enum(TIMEFRAME_CALENDAR_SPANS),
  z.enum(TIMEFRAME_AGENCY_SPANS),
  z.literal(TIMEFRAME_ALL),
  z.object({ span: z.enum(['last_days', 'next_days']), n: z.number().int().min(1).max(366) }).strict(),
]);
export const TimeframeProps = z
  .object({
    /** Count tiles, charts and records lists of the page; any entity. Or a count or a figure of the page's `data`: every
     *  tile that reads it (`source`) follows. */
    targets: z.array(NodeId).min(1).max(8),
    /** The date field each target narrows on; `fields` names another one for a target. */
    field: z.string(),
    fields: z.record(NodeId, z.string()).optional(),
    label: Label.optional(),
    /** The choices, as one segmented row; the first is the period until the reader picks one. */
    spans: z.array(TimeframeSpan).min(2).max(SEGMENTED_MAX_OPTIONS).optional(),
  })
  .strict();
