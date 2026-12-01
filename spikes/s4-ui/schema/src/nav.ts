// Navigation and screens.
import { z } from 'zod';
import { Args, Cel, IconName, Label, NodeId, PageId, SIZE_CLASSES } from './common.ts';
import { QueryRef, RouteRef } from './refs.ts';
import { CommandAction } from './actions.ts';

const NavPattern = z.enum(['bottom-tabs', 'rail', 'sidebar']);
export const Navigation = z
  .object({
    format: z.literal('ui/1'),
    id: z.string(),
    pattern: z.partialRecord(z.enum(SIZE_CLASSES), NavPattern),
    items: z
      .array(
        z
          .object({
            id: NodeId,
            label: Label,
            icon: IconName,
            route: RouteRef.optional(),
            args: Args.optional(),
            href: z.string().optional(),
            kind: z.enum(['route', 'link']).optional(),
            requires_query: QueryRef.optional(),
            show_if: Cel.optional(),
            group: z.string().optional(),
          })
          .strict(),
      )
      .min(1)
      // what one principal sees after pruning is limited per pattern by the validator (7 tabs, 12 in a sidebar)
      .max(40),
    groups: z.array(z.object({ id: z.string(), label: Label, collapsed: z.boolean().optional() }).strict()).optional(),
    quick_actions: z.array(CommandAction).max(3).optional(),
  })
  .strict();
export type Navigation = z.infer<typeof Navigation>;

export const Screens = z
  .object({
    format: z.literal('ui/1'),
    home: RouteRef,
    routes: z.record(PageId, z.object({ variants: z.array(z.object({ when: Cel.optional(), page: RouteRef }).strict()).min(1) }).strict()),
  })
  .strict();
export type Screens = z.infer<typeof Screens>;
