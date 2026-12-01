import { z } from 'zod';
import { Args, Label, PerClass } from '../common.ts';
import { CommandRef, QueryRef, RouteRef } from '../refs.ts';
import { Binding } from './binding.ts';

const CalView = z.enum(['agenda', 'day', 'week', 'month', 'resources']);
export const CalendarProps = z
  .object({
    ...Binding,
    title: Label.optional(),
    views: PerClass(z.array(CalView).min(1)),
    event: z.object({ title: z.string(), start: z.string(), end: z.string(), color_by: z.string().optional(), resource: z.string().optional() }).strict(),
    resources: z.object({ query: QueryRef, group_by: z.string().optional() }).strict().optional(),
    drag: z.object({ command: CommandRef }).strict().optional(),
    create: z.object({ command: CommandRef, label: Label.optional() }).strict().optional(),
    /** Records API: the item's field naming its IANA zone (items sit on their wall-time day in that zone). */
    zone_field: z.string().optional(),
    /** Records API: the route an item leads to (`row` is the item). */
    item_route: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
  })
  .strict();
