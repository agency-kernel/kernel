// Navigation and screens.
import { z } from 'zod';
import { Args, Cel, IconName, Label, map, NodeId, PageId, SIZE_CLASSES } from './common.ts';
import { QueryRef, RouteRef } from './refs.ts';
import { CommandAction } from './actions.ts';
import { modeSwitchProps } from './blocks/mode-switch.ts';

const NavPattern = z.enum(['bottom-tabs', 'rail', 'sidebar']);

/** Most record sources one search may read (the pruned navigation items are searched too, always). */
export const SEARCH_MAX_SOURCES = 6;
/** Most fields shown beside a hit's name. */
export const SEARCH_MAX_DETAILS = 3;
/** One record source of the shell's search (Mod+K): a list query, the field each hit is named by, and the route a hit
 * opens with the row's id as `arg`. `details`: fields of the same row shown beside the name (a colleague's role and
 * school), as the caller reads them: one the server hides or leaves empty is not shown, and none is searched. `query` and `route` are references, so the walk drops the whole source for a role
 * set that may not read the query or open the route. */
export const SearchSource = z
  .object({
    id: NodeId,
    label: Label,
    query: QueryRef,
    label_field: z.string().regex(/^[a-z_][a-z0-9_]*$/),
    details: z.array(z.string().regex(/^[a-z_][a-z0-9_]*$/)).min(1).max(SEARCH_MAX_DETAILS).optional(),
    route: RouteRef,
    arg: z.string().regex(/^[a-z_][a-z0-9_]*$/).optional(),
  })
  .strict();
export const Search = z.object({ sources: z.array(SearchSource).max(SEARCH_MAX_SOURCES).optional() }).strict();
/** The shell's inbox bell: the signed-in person's unread messages, counted through a query of kind `inbox`, and the
 * page that lists them. `query` and `route` are references, so the walk drops the bell for a role set that may not read
 * the query or open the route. */
export const Bell = z.object({ query: QueryRef, route: RouteRef, args: Args.optional(), label: Label.optional() }).strict();
/** A count drawn on a navigation item's icon, like the bell's (G-PCL-2): `total`, the rows a list query reads (its
 * `total`); `unread`, the unread messages of an inbox query;
 * `to_book`, the meetings of a bookings query the reader still has to book (RULE-COL-023). `query` is a reference, so the walk drops the badge, not
 * the item, for a role set that may not read it. */
export const NavBadge = z.object({ query: QueryRef, count: z.enum(['total', 'unread', 'to_book']).optional() }).strict();
/** G-PCC-PW10: the shell's user menu at every size. Its trigger names the signed-in person: `name_from`, a field of the
 * first row of a list query (one reading the person's own record, `self: "true"`); its `items` are pages of their own
 * (a profile), each a route reference, so the walk drops an item a role set may not open, and the name for a role set
 * that may not read the query. The header's light/dark switch and sign out sit in it, after the items.
 * `roles` (G-PCC #380): a label per role, in plain words ("Coordinator"); the menu names the reader's own roles beside
 * their name, in the order declared, from the role set the document is compiled for. */
export const UserMenu = z
  .object({
    name_from: z.object({ query: QueryRef, field: z.string().regex(/^[a-z][a-z0-9_]*$/) }).strict().optional(),
    items: z.array(z.object({ label: Label, route: RouteRef, args: Args.optional(), icon: IconName.optional() }).strict()).max(5).optional(),
    // the labels sit under `labels` (a free key, REF_FREE_KEYS): their keys are the tenant's roles, never references
    roles: z.object({ labels: map(Label) }).strict().optional(),
  })
  .strict();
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
            // `help`: the web shell opens its help panel (`GET /v1/help`: the caller's own text, the agency's phone and
            // link); `href` is where a client without the panel goes, so a help item needs one
            kind: z.enum(['route', 'link', 'help']).optional(),
            requires_query: QueryRef.optional(),
            show_if: Cel.optional(),
            group: z.string().optional(),
            // `footer`: drawn at the foot of the sidebar or rail (help, settings); on bottom tabs it goes under "more"
            place: z.enum(['main', 'footer']).optional(),
            // G-PCL-2: a count on the item's icon (open tasks, unread messages); none at 0
            badge: NavBadge.optional(),
            // G-PCC-PW11: the modes of the shell's mode switch (its options' ids) the item's page belongs to; the switch
            // marks that mode on the page, not only on the mode's own route
            contexts: z.array(NodeId).min(1).max(5).optional(),
          })
          .strict(),
      )
      .min(1)
      // the file may hold up to 100 items for all role sets together; what one principal sees after pruning is limited
      // per role set and pattern by the validator (7 tabs, 12 in a sidebar, 12 in a group) (G133)
      .max(100),
    // G-PCL-8: a group may carry an icon, drawn before its label as an item's
    groups: z.array(z.object({ id: z.string(), label: Label, icon: IconName.optional(), collapsed: z.boolean().optional() }).strict()).optional(),
    // G-PCL-2: the bottom tabs. `labels: false` draws icons only; each label stays the tab's accessible name
    tabs: z.object({ labels: z.boolean().optional() }).strict().optional(),
    quick_actions: z.array(CommandAction).max(3).optional(),
    // the shell's search (Mod+K); absent: no search
    search: Search.optional(),
    // the shell's light/dark switch (the reader's choice, kept on the device); absent: no switch
    scheme_switch: z.boolean().optional(),
    // G105: "Sign out" in the shell header; absent: none. It forgets this tab's sign-in, then opens the identity
    // provider's end-session URL (`end_session`: https on one of the tenant's `link_hosts`), or the app's start page
    // without one
    sign_out: z.object({ end_session: z.string().max(500).optional() }).strict().optional(),
    // a mode switch in the shell header (mode-switch@1's props: two to five modes, each an explicit route, pruned like
    // any route reference); absent: none. Drawn by a client whose manifest lists mode-switch@1.
    mode_switch: modeSwitchProps({ Label, RouteRef, Args }).optional(),
    // G-PCC-PW10: the header's user menu at every size (absent: the header's controls fold into one at the compact
    // size only, G-PCM2-MENU); drawn by the web shell
    user_menu: UserMenu.optional(),
    // the inbox bell in the shell header (unread count, opens the inbox page); absent: none. Drawn by a client whose
    // manifest lists inbox@1 (it reads the inbox read model as the block does).
    bell: Bell.optional(),
    // ADR 036: this app shows the popups the server answers for the person signed in; absent: it never asks
    popups: z.boolean().optional(),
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
