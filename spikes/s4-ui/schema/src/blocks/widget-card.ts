// `widget-card@1` (G-UIK-4, UI parity audit 22 Dec): a dashboard's framed widget. Its header holds a registry icon, the
// title, an optional uppercase overline above it and the total of a query after it, and the node's own `actions` drawn
// as icon buttons (pruned per principal like every other action). Its body is a short list of a query's rows: a title
// field, muted meta fields, a link per row, an empty state and a "see all" link. `variant: section` draws the header
// alone, unframed: the section header a dashboard puts above a group of blocks.
import { z } from 'zod';
import { Args, IconName, Label } from '../common.ts';
import { QueryRef, RouteRef } from '../refs.ts';

const FieldName = z.string().min(1).max(64);

export const WidgetCardProps = z
  .object({
    title: Label,
    /** A registry icon before the title (runtime/src/registry); an unknown name draws nothing. */
    icon: IconName.optional(),
    /** A short uppercase line above the title ("This week"). */
    overline: Label.optional(),
    /** The total of a query (a count or a list) after the title. A reader who may not run it gets no count (the walk
     *  drops the object holding a denied reference); the header stays. */
    count: z.object({ query: QueryRef }).strict().optional(),
    /** `card` (default): framed, with the list below. `section`: the header alone, unframed, as a section header (its
     *  `list`, `empty` and `more` are not drawn). */
    variant: z.enum(['card', 'section']).optional(),
    /** The card's rows: `title` names each one, `meta` fields follow it muted; `link` opens a row (its args are paths over
     *  the page scope and `row`, or a quoted literal, as a row action's). Dropped as a whole for a reader who may not run the query. */
    list: z
      .object({
        query: QueryRef,
        title: FieldName,
        meta: z.array(FieldName).max(4).optional(),
        max: z.number().int().min(1).max(20).optional(),
        link: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
      })
      .strict()
      .optional(),
    /** The line shown when the list has no row. */
    empty: Label.optional(),
    /** A "see all" link under the list. */
    more: z.object({ route: RouteRef, args: Args.optional(), label: Label }).strict().optional(),
  })
  .strict();
