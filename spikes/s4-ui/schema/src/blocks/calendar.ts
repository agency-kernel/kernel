import { z } from 'zod';
import { Args, Label, map, PerClass, ToneName } from '../common.ts';
import { CommandRef, QueryRef, RouteRef } from '../refs.ts';
import { Binding } from './binding.ts';

const CalView = z.enum(['agenda', 'day', 'week', 'month', 'resources']);
/** A tone per item, by a field's value (config, never code): an item whose value has no tone keeps its source's. */
const ColorBy = z.object({ field: z.string(), tone_map: map(ToneName) }).strict();
/** The most layers a calendar draws besides its own items. */
export const CALENDAR_MAX_LAYERS = 8;
/** A calendar layer (B9, G55): a further source of items (holidays, personal notes) read by its own query, drawn in a
 *  registry tone (its legend swatch), shown unless the reader turns it off. Its refs are walked like the block's: a
 *  layer whose query the reader may not run is pruned, an `item_route` they may not open is dropped. */
export const CalendarLayer = z
  .object({
    id: z.string().regex(/^[a-z][a-z0-9_]*$/).max(48),
    label: Label.optional(),
    query: QueryRef,
    args: Args.optional(),
    event: z.object({ title: z.string(), start: z.string(), end: z.string().optional() }).strict(),
    /** The item's field naming its IANA zone; date-only values (`YYYY-MM-DD`) cover their days in any zone. */
    zone_field: z.string().optional(),
    item_route: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
    /** Shown when the page opens (default true); the reader turns each layer on or off. */
    default_on: z.boolean().optional(),
    tone: ToneName.optional(),
    /** A tone per item, by a field's value (config, never code). */
    color_by: ColorBy.optional(),
    /** A filter the reader picks (a holiday layer's zone): sent as `f.<field>`; empty is every value. With `or_empty`, a
     *  pick also keeps the items with no value (national holidays beside a zone's, G-PCB-7). */
    choose: z
      .object({ field: z.string(), label: Label.optional(), options: z.array(z.string()).min(1).max(50), value: z.string().optional(), or_empty: z.boolean().optional() })
      .strict()
      .optional(),
  })
  .strict();
export const CalendarProps = z
  .object({
    ...Binding,
    title: Label.optional(),
    views: PerClass(z.array(CalView).min(1)),
    /** `color_by` tones the block's own items as a layer's are (G-PCB-1). */
    event: z.object({ title: z.string(), start: z.string(), end: z.string(), color_by: ColorBy.optional(), resource: z.string().optional() }).strict(),
    resources: z.object({ query: QueryRef, group_by: z.string().optional() }).strict().optional(),
    drag: z.object({ command: CommandRef }).strict().optional(),
    create: z.object({ command: CommandRef, label: Label.optional() }).strict().optional(),
    /** Records API: the item's field naming its IANA zone (items sit on their wall-time day in that zone). */
    zone_field: z.string().optional(),
    /** Records API: the route an item leads to (`row` is the item). */
    item_route: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
    /** The legend name of the block's own items when it has layers (default: the title). */
    layer_label: Label.optional(),
    /** Further sources drawn on the same calendar (G55); ids are unique and never `main` (the block's own items). */
    layers: z
      .array(CalendarLayer)
      .max(CALENDAR_MAX_LAYERS)
      .refine((ls) => new Set(ls.map((l) => l.id)).size === ls.length && !ls.some((l) => l.id === 'main'), { message: 'layer ids are unique and not main' })
      .optional(),
  })
  .strict();
