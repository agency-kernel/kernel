import { z } from 'zod';
import { Label, NodeId } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** Filter operators and relative spans of the records API (docs/filters.md). Which apply to a field comes from
 * its kind in the blueprint, as the kernel computes it (`packs/<pack>/generated/filter-operators.json`, and the meta
 * at run time), never from the UI config. */
export const FILTER_OPS = ['eq', 'in', 'not_in', 'range', 'relative', 'is_empty', 'is_not_empty', 'contains', 'starts_with', 'contains_any'] as const;
export type FilterOp = (typeof FILTER_OPS)[number];
export const FILTER_SPANS = ['today', 'this_week', 'this_month', 'last_3_months', 'this_year', 'last_days', 'next_days'] as const;
/** One field offered by a filter bar: the field, its label, a subset of its operators, and for references the query
 * that lists the options (typed: walked by the access check like any query). */
const FilterBarField = z.union([
  z.string(),
  z
    .object({
      field: z.string(),
      label: Label.optional(),
      ops: z.array(z.enum(FILTER_OPS)).min(1).optional(),
      query: QueryRef.optional(),
      value: z.string().optional(),
      option_label: z.string().optional(),
    })
    .strict(),
]);
/** A filter bar over one or more tables of the page (`targets`), count tiles with their own query (G7: counts over
 * the period the reader picks) or charts over count queries (G-PCL-18): its state is their `filter` argument. A bar is sent
 * only with at least one of its targets (a principal who may not read the list gets no bar either). */
export const FilterBarProps = z
  .object({
    targets: z.array(NodeId).min(1).max(4),
    title: Label.optional(),
    fields: z.array(FilterBarField).min(1).max(8),
    /** Allow OR groups (an alternative term next to a term). */
    groups: z.boolean().optional(),
  })
  .strict();
