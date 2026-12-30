// `filter-panel@1` (back-office block B1): one widget per field, each a fixed kind that maps to one operator of the
// records API's filter vocabulary (docs/filters.md). The panel writes the same page state as `filter-bar@1`, so its
// target tables read it as their `filter` argument; which operators a field takes still comes from the blueprint.
import { z } from 'zod';
import { Label, NodeId } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** Widget kinds and the one operator each emits. */
export const FILTER_PANEL_KINDS = ['chips', 'date_range', 'presets', 'ref', 'yes_no', 'text', 'ranges', 'values'] as const;
export type FilterPanelKind = (typeof FILTER_PANEL_KINDS)[number];
export const FILTER_PANEL_OP: Record<FilterPanelKind, 'in' | 'range' | 'relative' | 'eq' | 'contains'> = {
  chips: 'in',
  date_range: 'range',
  presets: 'relative',
  ref: 'eq',
  yes_no: 'eq',
  // G-PCA-17: free text, as the filter bar's text term; `op: eq` makes it an exact match
  text: 'contains',
  // G-PCW-19: named ranges of a number (a count: « waiting » at 0, « paired » at 1 or more), one pressed at a time
  ranges: 'range',
  // the values the list's own rows hold, read when the reader opens it (docs/filters.md, `/values`)
  values: 'in',
};
/** The operators a `text` widget may emit (`op`; default `contains`). */
export const FILTER_PANEL_TEXT_OPS = ['contains', 'eq'] as const;
/** Most fields one panel offers: the records API's default `records.filter_max_terms`. */
export const FILTER_PANEL_MAX_FIELDS = 20;

/** A relative span as a preset button: a fixed span, or a counted one (`last_days` / `next_days` with `n`). */
const Preset = z.union([z.enum(['today', 'this_week', 'this_month', 'this_term', 'this_school_year', 'last_3_months', 'this_year']), z.object({ span: z.enum(['last_days', 'next_days']), n: z.number().int().min(1).max(366) }).strict()]);

/** Most named ranges one `ranges` widget offers. */
export const FILTER_PANEL_MAX_RANGES = 8;
/** G-PCW-19: a named range of a number, as the records API's `range`: `from` inclusive, `to` exclusive, either may be
 *  absent but not both (« paired »: from 1; « waiting »: from 0 to 1). */
const NumberRange = z
  .object({ label: Label, from: z.number().finite().optional(), to: z.number().finite().optional() })
  .strict()
  .refine((r) => r.from !== undefined || r.to !== undefined, { message: 'a range has a from, a to or both' })
  .refine((r) => r.from === undefined || r.to === undefined || r.from < r.to, { message: 'a range\'s from is below its to' });

const FilterPanelField = z
  .object({
    field: z.string(),
    kind: z.enum(FILTER_PANEL_KINDS),
    label: Label.optional(),
    /** Options listed by a query (refs, or chips over a reference): typed, walked by the access check. */
    query: QueryRef.optional(),
    value: z.string().optional(),
    option_label: z.string().optional(),
    /** `presets` only: the buttons offered, in order (default: today, this week, this month). */
    presets: z.array(Preset).min(1).max(8).optional(),
    /** `text` only (G-PCA-17): `contains` (default) or `eq`, the one operator the typed text is sent with. */
    op: z.enum(FILTER_PANEL_TEXT_OPS).optional(),
    /** `chips` only: the values offered, in this order, out of the field's own (its lifecycle states or closed list);
     *  absent: all of them. A page for a narrower audience lists only the states it may show (a family's sessions). */
    options: z.array(z.string().max(64)).min(1).max(FILTER_PANEL_MAX_FIELDS).optional(),
    /** `ranges` only (G-PCW-19): the named ranges offered, in order; pressing one sends its `range`, again clears it. */
    ranges: z.array(NumberRange).min(1).max(FILTER_PANEL_MAX_RANGES).optional(),
  })
  .strict()
  .refine((f) => (f.kind === 'ranges') === (f.ranges !== undefined), { message: 'a ranges widget lists its ranges, and only it does', path: ['ranges'] })
  .refine((f) => f.kind !== 'values' || (f.query === undefined && f.value === undefined && f.option_label === undefined), { message: 'a values widget reads its choices from the list itself: it takes no query', path: ['query'] });
/** Typed filter widgets over target tables, count tiles or charts over count queries (G-PCL-18). */
export const FilterPanelProps = z
  .object({
    targets: z.array(NodeId).min(1).max(4),
    title: Label.optional(),
    fields: z.array(FilterPanelField).min(1).max(FILTER_PANEL_MAX_FIELDS),
    /** Fold the panel behind its title (the count of active filters shows on it). */
    collapsible: z.boolean().optional(),
    /** G-PCA-16: the fields from this index on fold behind "More filters" (open while one of them holds a value). */
    more_after: z.number().int().min(1).max(FILTER_PANEL_MAX_FIELDS).optional(),
    /** G-RESP-3: `auto` (default) a button and a bottom sheet below 768 px, the inline panel from there up; `inline`
     *  or `sheet` at every width. In the sheet the widgets change a draft, applied when the sheet closes. */
    presentation: z.enum(['auto', 'inline', 'sheet']).optional(),
  })
  .strict();
