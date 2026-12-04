// `chart@1`: counts of records grouped by one field (a category per value), one series per count, drawn as bars
// (side by side or stacked), a line or a donut, with a legend. Data-driven: each series is a count query of the
// records API (`/count?by=<field>`), so a series can split one entity (a status filter in its args) or count another
// entity over the same categories. Colours are tone registry names (theme tokens), never values.
import { z } from 'zod';
import { Args, Label, ToneName } from '../common.ts';
import { QueryRef } from '../refs.ts';

export const CHART_KINDS = ['bar', 'stacked_bar', 'line', 'donut'] as const;
export type ChartKind = (typeof CHART_KINDS)[number];
export const CHART_MAX_SERIES = 8;
export const CHART_MAX_TOP = 50;
export const CHART_DEFAULT_TOP = 10;

const Field = z.string().regex(/^[a-z][a-z0-9_]*$/);

const ChartSeries = z
  .object({
    label: Label,
    /** The count query of this series; the chart's own `query` when absent. */
    query: QueryRef.optional(),
    /** Added to the query's args (e.g. `f.status` to count one status of the entity). */
    args: Args.optional(),
    /** The category field of this series' entity, when it is named differently from the chart's `by`. */
    by: Field.optional(),
    /** A tone registry name; `category.<n>` by position when absent. */
    tone: ToneName.optional(),
  })
  .strict();

export const ChartProps = z
  .object({
    /** The count query every series reads unless it names its own (and the query a filter control targets). */
    query: QueryRef,
    args: Args.optional(),
    /** The field the counts are grouped by: one category per value. */
    by: Field,
    kind: z.enum(CHART_KINDS).optional(),
    /** Bars only: `horizontal` (one row per category, the default) or `vertical`. */
    orientation: z.enum(['horizontal', 'vertical']).optional(),
    counts: z.array(ChartSeries).min(1).max(CHART_MAX_SERIES),
    /** The categories with the largest totals (ties by name, then value). */
    top: z.number().int().min(1).max(CHART_MAX_TOP).optional(),
    /** Names of the categories when the field holds references: a list query, its value and label fields. */
    categories: z.object({ query: QueryRef, value: Field.optional(), label: Field.optional() }).strict().optional(),
    title: Label.optional(),
    /** Each category's name beside its bar; hidden by default (the name shows in the tooltip). */
    category_axis: z.boolean().optional(),
    /** The total at the end of each bar (bars only); shown by default. */
    totals: z.boolean().optional(),
  })
  .strict();
