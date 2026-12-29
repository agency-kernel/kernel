// `chart@1`: counts of records grouped by one field (a category per value), one series per count, drawn as bars
// (side by side or stacked), a line or a donut, with a legend. Data-driven: each series is a count query of the
// records API (`/count?by=<field>`), so a series can split one entity (a status filter in its args) or count another
// entity over the same categories, a control's fields mapped to its own (`fields`, G-PCL-33). Colours are tone registry
// names (theme tokens), never values.
import { z } from 'zod';
import { Args, Label, ToneName } from '../common.ts';
import { QueryRef } from '../refs.ts';

export const CHART_KINDS = ['bar', 'stacked_bar', 'line', 'donut'] as const;
export type ChartKind = (typeof CHART_KINDS)[number];
export const CHART_MAX_SERIES = 8;
export const CHART_MAX_TOP = 50;
export const CHART_DEFAULT_TOP = 10;
/** Blocks that load as one against the page's query budget (G-PCA2-8): a chart reads every series' count and its
 *  category names in one load, as a picker's search has its own lazy budget. */
export const ONE_LOAD_BLOCKS: ReadonlySet<string> = new Set(['chart@1']);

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
    /** G-PCL-33: the field of this series' entity that each field a control sends filters (the control's field, named on
     *  the chart's entity, to this series' own). A series counting another entity than its controls' maps every
     *  field they send; renamed in the filter this series is sent, values unchanged. G-PCL-34: a field mapped to null
     *  is left out, a decided choice: the series is not narrowed by it (its entity has no such field), and its legend
     *  says so. */
    fields: z.record(Field, Field.nullable()).optional(),
    /** A tone registry name; `category.<n>` by position when absent. */
    tone: ToneName.optional(),
    /** The series' colour at this opacity (0.1–1; G-PCA2-4): a lighter shade of a status tone, never a colour value. */
    opacity: z.number().min(0.1).max(1).optional(),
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
    /** A line under the title, shown once the chart has bars (G-PCA2-4): `{count}` is the number of categories shown;
     *  `{ one, other }` gives the singular and the plural. Hidden while loading, on error and when empty. */
    subtitle: z.union([Label, z.object({ one: Label, other: Label }).strict()]).optional(),
    /** The chart's own empty text and hint (nothing counted), instead of the platform's. */
    empty: z.object({ title: Label, hint: Label.optional() }).strict().optional(),
    /** The chart's own error text (a count refused or failed), instead of the platform's. */
    error: Label.optional(),
    /** The legend's series are toggles (G-PCA2-4): a series switched off is not drawn and leaves the totals; all
     *  start on. Without it, the legend only names the series. */
    toggles: z.boolean().optional(),
  })
  .strict();
