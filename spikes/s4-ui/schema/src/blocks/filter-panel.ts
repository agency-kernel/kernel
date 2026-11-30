// `filter-panel@1` (back-office block B1): one widget per field, each a fixed kind that maps to one operator of the
// records API's filter vocabulary (docs/filters.md). The panel writes the same page state as `filter-bar@1`, so its
// target tables read it as their `filter` argument; which operators a field takes still comes from the blueprint.
// Prototype against the planned F0-a layout: the shared types are passed in until the schema split lands, then this
// module imports them directly.
import { z } from 'zod';

/** Widget kinds and the one operator each emits. */
export const FILTER_PANEL_KINDS = ['chips', 'date_range', 'presets', 'ref', 'yes_no'] as const;
export type FilterPanelKind = (typeof FILTER_PANEL_KINDS)[number];
export const FILTER_PANEL_OP: Record<FilterPanelKind, 'in' | 'range' | 'relative' | 'eq'> = {
  chips: 'in',
  date_range: 'range',
  presets: 'relative',
  ref: 'eq',
  yes_no: 'eq',
};
/** Most fields one panel offers: the records API's default `records.filter_max_terms`. */
export const FILTER_PANEL_MAX_FIELDS = 20;

/** A relative span as a preset button: a fixed span, or a counted one (`last_days` / `next_days` with `n`). */
const Preset = z.union([z.enum(['today', 'this_week', 'this_month']), z.object({ span: z.enum(['last_days', 'next_days']), n: z.number().int().min(1).max(366) }).strict()]);

export function filterPanelProps(t: { Label: z.ZodTypeAny; QueryRef: z.ZodTypeAny; NodeId: z.ZodTypeAny }) {
  const Field = z
    .object({
      field: z.string(),
      kind: z.enum(FILTER_PANEL_KINDS),
      label: t.Label.optional(),
      /** Options listed by a query (refs, or chips over a reference): typed, walked by the access check. */
      query: t.QueryRef.optional(),
      value: z.string().optional(),
      option_label: z.string().optional(),
      /** `presets` only: the buttons offered, in order (default: today, this week, this month). */
      presets: z.array(Preset).min(1).max(8).optional(),
    })
    .strict();
  return z
    .object({
      targets: z.array(t.NodeId).min(1).max(4),
      title: t.Label.optional(),
      fields: z.array(Field).min(1).max(FILTER_PANEL_MAX_FIELDS),
      /** Fold the panel behind its title (the count of active filters shows on it). */
      collapsible: z.boolean().optional(),
    })
    .strict();
}
