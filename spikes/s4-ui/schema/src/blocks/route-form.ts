import { z } from 'zod';
import { Args, Label, role } from '../common.ts';
import { CallRef, QueryRef, RouteRef } from '../refs.ts';

/** A form posting to a declared module route (`call`): one field per declared input it lays out (`inputs`, in order;
 * all when absent), the path's placeholders filled from `args`, each refusal at its input or above the form. */
export const RouteFormProps = z
  .object({
    call: CallRef,
    args: Args.optional(),
    title: Label.optional(),
    inputs: z.array(z.string().regex(/^[a-z][a-z0-9_]*$/)).max(20).optional(),
    on_success: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
    /** Where each `ref` input picks from: a query, the column sent and the column shown. A source Cedar refuses is
     * removed with its query (the input then offers nothing). */
    sources: role(z.record(z.string().regex(/^[a-z][a-z0-9_]*$/), z.object({ query: QueryRef, value: z.string(), label: z.string() }).strict()), 'map').optional(),
    /** Where a visible conflict links to (`conflict.id` and the like in `args`). */
    conflict_link: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
  })
  .strict();
