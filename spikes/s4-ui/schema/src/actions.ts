// Actions (2.9): a closed union.
import { z } from 'zod';
import { Args, Cel, essential, IconName, Label, ToneName } from './common.ts';
import { CallRef, CommandRef, PluginRef, QueryRef, RouteRef } from './refs.ts';

// ---- actions (2.9): a closed union, nothing else is allowed
export const CommandAction = z
  .object({
    command: CommandRef,
    args: Args.optional(),
    label: Label.optional(),
    confirm: z.object({ t: z.string(), danger: z.boolean().optional() }).strict().optional(),
    on_success: z.union([z.literal('refresh'), z.object({ route: RouteRef, args: Args.optional() }).strict()]).optional(),
    presentation: z.enum(['button', 'menu', 'swipe', 'fab']).optional(),
    /** An icon-only button (the label becomes its accessible name), coloured by a tone from the tone registry. */
    icon: IconName.optional(),
    tone: ToneName.optional(),
    show_if: Cel.optional(),
    /** One value asked before running (a select over a query's rows), sent as `field`. */
    input: essential(z.object({ field: z.string(), query: QueryRef, value: z.string(), label: z.string(), prompt: Label.optional() }).strict().optional()),
    /** The command's inputs are asked in a form on a route (a dialog drawer): the button opens it, gated on the
     *  command's flag like any command action; the form runs the command. */
    form: essential(z.object({ route: RouteRef, args: Args.optional() }).strict().optional()),
  })
  .strict();
export const RouteAction = z.object({ route: RouteRef, args: Args.optional(), label: Label.optional(), show_if: Cel.optional() }).strict();
export const LinkAction = z.object({ link: z.string(), label: Label, show_if: Cel.optional() }).strict();
export const PluginAction = z.object({ plugin: PluginRef, args: Args.optional(), label: Label }).strict();
/** Opens the form (a dialog drawer on a route) that posts to a declared module route: shown only to whom may make the
 * call and open the form. */
export const CallAction = z.object({ call: CallRef, form: z.object({ route: RouteRef, args: Args.optional() }).strict(), label: Label.optional(), icon: IconName.optional(), tone: ToneName.optional(), show_if: Cel.optional() }).strict();
export const Action = z.union([CommandAction, RouteAction, LinkAction, PluginAction, CallAction]);
export type Action = z.infer<typeof Action>;
export type CommandAction = z.infer<typeof CommandAction>;
