import { z } from 'zod';
import { At, Args, Density, essential, FormatName, IconName, Label, map, NodeId, ToneName } from '../common.ts';
import { BindingRef, CallRef, CommandRef, QueryRef, RouteRef } from '../refs.ts';
import { CallAction, CommandAction, RouteAction } from '../actions.ts';
import { Binding } from './binding.ts';
import { TABLE_MAX_COLUMNS, TABLE_MAX_OWN_FIELDS, TABLE_MAX_ROW_ACTIONS } from './table-limits.ts';

// ---- block props (the 5 spike blocks + notice; map is catalogued but no renderer ships it)
const Column = z
  .object({
    field: z.string(),
    label: Label.optional(),
    format: FormatName.optional(),
    sort: z.boolean().optional(),
    at: At.optional(),
    /** Cells (Phase 1): a second, muted line from another field of the row, and an icon registry name before the value. */
    secondary: z.string().optional(),
    /** G-UIK-3: how the second line draws: its own format and value -> tone map (`{ format: pill }` puts a pill under
     *  the value, two stacked pills when the value is a pill too). Without it, muted text. */
    secondary_as: z.object({ format: FormatName, tone_map: map(ToneName).optional() }).strict().optional(),
    icon: IconName.optional(),
    /** A `pill` column's value -> tone map (G25): config, never code; a value the map lacks is neutral. */
    tone_map: map(ToneName).optional(),
    /** G-PCL-6: a `pill` column's value -> registry icon map: a value it names draws an outlined pill with that icon
     *  before its text (in the value's tone); a value the map lacks keeps the plain pill. */
    icon_map: map(IconName).optional(),
    /** A `steps` column's steps in order (G25): each step's key in the value, its label, an icon. */
    steps: z.array(z.object({ key: z.string().max(64), label: Label, icon: IconName.optional() }).strict()).min(1).max(12).optional(),
    /** A `range`, `date_range` or `datetime_span` column (G-PCB-3, G-PCC-PW4, G-PCB-20): its field is the low end (the
     *  start), `to` the row's field of the high end (the end), `unit` shown after a `range`. A `counter` column
     *  (G-UIK-3): its field is the count, `to` the row's field of the total (`2/5`). */
    range: z.object({ to: z.string(), unit: Label.optional() }).strict().optional(),
    /** G-RESP-2: how much the column matters when the list is wider than its frame (1 most, 9 least). While the table
     *  does not fit, the column with the highest number hides first (a tie: the later column); a column without a
     *  priority never hides. Hidden columns are named in a note above the table; the row's detail still shows them. */
    priority: z.number().int().min(1).max(9).optional(),
  })
  .strict();
export const TableProps = z
  .object({
    ...Binding,
    /** Narrows the list to the page's record (G81): by filter field, the value it must equal, read from the record
     *  (`<data>.<field>`, a page data entry reading one record: a person's pairs by their `actor_id`), the route
     *  (`params.<name>`) or a quoted literal. Sent as equality filters of the list, which still runs under the reader's
     *  view: the value only narrows it. The renderer asks nothing while a value is empty (never the list unfiltered).
     *  Essential: a reader who may not read the record gets no table. */
    filter_from: essential(map(BindingRef).optional()),
    title: Label.optional(),
    columns: z.array(z.union([z.string(), Column])).min(1).max(TABLE_MAX_COLUMNS),
    /** Records API: the fields the tenant added to the entity (ADR 038) that the reader reads, as columns after the
     *  list's own, in the order the server serves them: the first `max` (default 6), never past the most columns a list
     *  has. They give way first where the list is wider than its frame (a note names them), and go into its export. They
     *  do not sort, and a list drawn as cards does not show them unless its `card` names one. */
    own_fields: z.object({ max: z.number().int().min(1).max(TABLE_MAX_OWN_FIELDS).optional() }).strict().optional(),
    row_action: z.union([RouteAction, CommandAction]).optional(),
    /** Commands and calls on the row, and links (G-PCB-16: a route action, such as opening the row's drawer). */
    row_actions: z.array(z.union([CommandAction, CallAction, RouteAction])).max(TABLE_MAX_ROW_ACTIONS).optional(),
    /** Row actions shown inline (0–8, default 3); the rest go into the row's overflow menu (block B2). */
    row_actions_inline: z.number().int().min(0).max(TABLE_MAX_ROW_ACTIONS).optional(),
    collapse: z.literal('cards').optional(),
    /** G-RESP-2: the widest size class at which a `collapse: cards` list shows cards (default `compact`, a phone;
     *  `medium` or `expanded` for a tablet too). The reader's own pick on the view toggle still wins. */
    collapse_at: z.enum(['compact', 'medium', 'expanded']).optional(),
    /** A leading column with each row's position in the list (G47: a ranked list): offset plus index plus one, rows
     * with an equal `by` value (default: the list's sort field) sharing a rank; the first `podium` places (0–5, default
     * 3) are marked for the theme to draw. */
    rank: z.object({ label: Label.optional(), by: z.string().optional(), podium: z.number().int().min(0).max(5).optional() }).strict().optional(),
    card: z.object({ title: z.string(), meta: z.array(z.string()).optional(), badge: z.string().optional() }).strict().optional(),
    /** G-UIK-2: the row's details open in place, under the row, from a toggle in its first cell (an alternative to a
     *  drawer): key-value cards, each with a registry icon, a title and 1-4 columns. Fields are the list's own: only
     *  what its query returned is shown, so the details read nothing more. Drawn by the records table only: its cards
     *  view, the mock table and native ignore it (a list with `collapse: cards` has no details on a phone). */
    row_detail: z
      .object({
        label: Label.optional(),
        sections: z.array(z.object({ label: Label.optional(), icon: IconName.optional(), columns: z.number().int().min(1).max(4).optional(), fields: z.array(z.string()).min(1).max(24) }).strict()).min(1).max(8),
      })
      .strict()
      .optional(),
    /** The list's own empty state: its line (`label`), and above it (G-PCL-4) a registry icon and a title. */
    empty: z.object({ label: Label, icon: IconName.optional(), title: Label.optional(), action: CommandAction.optional() }).strict().optional(),
    drag_source: z.object({ drop_on: NodeId, command: CommandRef, args: Args.optional() }).strict().optional(),
    density: Density.optional(),
    variant: z.enum(['default', 'checklist']).optional(),
    labels: map(z.string()).optional(),
    /** G-PCA-21: this list's own wording of option and state values, by field then value (`{ gender: { female: Girl } }`),
     *  over the entity's labels: in its cells, cards and filters, and in a filter panel targeting it. A value the map
     *  lacks keeps the entity's label; the values themselves (what filters send) never change. */
    option_labels: map(map(Label)).optional(),
    /** Server-side list controls (records API): free-text search, filters, page size, export, list/cards toggle. A
     *  filter (an equality, `f.<field>`) draws its field's choices (its `query`'s rows, the list's states, the field's
     *  options), yes/no or a text box, by the kernel's operators; a field with none (a number, a date) is refused at
     *  compile time (`ui.table.filter_no_control`, G-PCW-24): a filter bar draws its range. */
    /** `chips` (RULE-LST-004): Enter turns what is typed into a chip the reader can remove, and the list holds what any
     *  of the chips, or the text being typed, finds. */
    search: z.object({ label: Label.optional(), chips: z.boolean().optional() }).strict().optional(),
    filters: z.array(z.object({ field: z.string(), label: Label.optional(), query: QueryRef.optional(), value: z.string().optional(), option_label: z.string().optional() }).strict()).max(20).optional(),
    /** Rows on a page; without it the agency's (`api.page_size`). The reader may choose another of the sizes the agency
     *  offers (`api.page_size_choices`); none is above `api.page_size_max` (ds-paging-web). */
    page_size: z.number().int().min(5).max(100).optional(),
    /** f-bo-list-tools: `session` keeps this list's search, filters, sort, page, rows per page and view for the reader's
     *  session in this tab, per tenant, person, page and list: back on the page they find the list as they left it. Forgotten at
     *  sign-out. Only the control values are kept; the rows are read again. Records API lists only. */
    remember: z.enum(['session']).optional(),
    /** The pager (G-PCC-PW5): `numbered` (the default on the web, ds-paging-web) is a footer with "Showing x–y of n", the
     *  rows per page, Previous, the page numbers (first, last, around the current one), Next and a "Go to" page entry;
     *  `simple` (still the default of the native apps) shows Previous and Next. */
    pager: z.enum(['simple', 'numbered']).optional(),
    /** The toolbar (G-PCC-PW5): `full` (default) shows every filter, the view switch and export as labelled controls;
     *  `compact` folds the filters behind a Filters icon button that shows how many are set, and draws export and the
     *  view switch as named icon buttons. */
    toolbar: z.enum(['full', 'compact']).optional(),
    export: z.object({ label: Label.optional(), fields: z.array(z.string()).optional() }).strict().optional(),
    view_toggle: z.boolean().optional(),
    default_view: z.enum(['table', 'cards']).optional(),
    /** Records API: the row's field naming its IANA zone; its times show as wall times there (else the reader's). */
    zone_field: z.string().optional(),
    /** The list's create button: to a records form (`command`), or to a form posting to a declared module route (`call`,
     * e.g. a session or a series to create). Pruned with its ref, like an action. */
    create: z
      .union([
        z.object({ route: RouteRef, args: Args.optional(), label: Label.optional(), command: CommandRef }).strict(),
        z.object({ route: RouteRef, args: Args.optional(), label: Label.optional(), call: CallRef }).strict(),
      ])
      .optional(),
  })
  .strict();
