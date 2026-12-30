// Actions (2.9): a closed union.
import { z } from 'zod';
import { Args, Cel, essential, IconName, Label, NodeId, ToneName } from './common.ts';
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
    /** G-PCL-3: what a record's command action does while the record's flag says no: `disable` (the default) keeps it,
     *  disabled with the reason beside it; `hide` leaves it out: a table row's or card's actions (its overflow menu
     *  included) and a detail block's actions alike. The server still decides. */
    when_unavailable: z.enum(['hide', 'disable']).optional(),
    /** One value asked before running (a select over a query's rows), sent as `field`. */
    input: essential(z.object({ field: z.string(), query: QueryRef, value: z.string(), label: z.string(), prompt: Label.optional() }).strict().optional()),
    /** The command's inputs are asked in a form on a route (a dialog drawer): the button opens it, gated on the
     *  command's flag like any command action; the form runs the command. */
    form: essential(z.object({ route: RouteRef, args: Args.optional() }).strict().optional()),
  })
  .strict();
/** A link to a route. `icon` and `tone` (G-PCB-16): as on a command, an icon-only link named by its label (a table row's
 *  "open" eye), coloured by a tone; only row actions draw them. */
export const RouteAction = z.object({ route: RouteRef, args: Args.optional(), label: Label.optional(), icon: IconName.optional(), tone: ToneName.optional(), show_if: Cel.optional() }).strict();
export const LinkAction = z.object({ link: z.string(), label: Label, show_if: Cel.optional() }).strict();
/**
 * A link the server gives per record (G11: a session's join link): the declared GET module route `call`, its path's
 * `{name}`s from `args`, answers an object whose field `link_from` is the URL. Offered only when the route answers (who
 * and when are the server's: a refusal or an unknown record offers nothing) and the URL is https (http only to a
 * loopback host) on one of the tenant's `link_hosts`: checked when the screen is compiled (a tenant without hosts, or
 * a route that is not a GET, gets no action) and again on the URL the route gave, when it renders.
 *
 * `offered` (ADR 043): for a link that lives a minute. That GET route, asked when shown, says whether there is one;
 * `call` is asked at the click, and its URL may also be a path of the server that answered.
 */
export const LinkFromAction = z
  .object({ call: CallRef, link_from: z.string().regex(/^[a-z][a-z0-9_]*$/), offered: essential(z.strictObject({ call: CallRef })).optional(), args: Args.optional(), label: Label, show_if: Cel.optional() })
  .strict();
export const PluginAction = z.object({ plugin: PluginRef, args: Args.optional(), label: Label }).strict();
/** Opens the form (a dialog drawer on a route) that posts to a declared module route: shown only to whom may make the
 * call and open the form. */
export const CallAction = z.object({ call: CallRef, form: z.object({ route: RouteRef, args: Args.optional() }).strict(), label: Label.optional(), icon: IconName.optional(), tone: ToneName.optional(), show_if: Cel.optional() }).strict();
export const Action = z.union([CommandAction, RouteAction, LinkAction, LinkFromAction, PluginAction, CallAction]);
export type Action = z.infer<typeof Action>;
/** The most blocks one refresh action reads again. */
export const REFRESH_MAX_TARGETS = 6;
/**
 * k-list-refresh: reads the named blocks of the page again (each a block reading its own `query`: a list, a card, a
 * figure), keeping what the reader set on them (search, filters, sort, page). Only on a block node's own `actions`,
 * drawn on its header (a widget card's): an icon button named by `label` for a screen reader when `icon` is given. An
 * id the page does not declare is refused (`ui.refresh.unknown_target`); a target this principal does not get is left
 * out, and the action with it when none is left. It reads nothing a page load would not.
 */
export const RefreshAction = z
  .object({ refresh: z.array(NodeId).min(1).max(REFRESH_MAX_TARGETS), label: Label, icon: IconName.optional(), show_if: Cel.optional() })
  .strict();
/** A block node's own actions: the action union, and reading blocks of the page again. */
export const NodeAction = z.union([...Action.options, RefreshAction]);
export type NodeAction = z.infer<typeof NodeAction>;
export type CommandAction = z.infer<typeof CommandAction>;
