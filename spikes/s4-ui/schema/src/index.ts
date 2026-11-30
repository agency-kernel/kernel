// Format `ui/1`: the tenant-authored UI config (input of the compiler) and the compiled screen document
// (output, what clients render). In production these types are generated from the Rust kernel types;
// here zod is the source and `scripts/emit-json-schema.ts` emits the JSON Schema.
import { z } from 'zod';
import { filterPanelProps } from './blocks/filter-panel.ts';
import { TABLE_MAX_COLUMNS, TABLE_MAX_ROW_ACTIONS } from './blocks/table-limits.ts';
export * from './blocks/table-limits.ts';
import { modeSwitchProps } from './blocks/mode-switch.ts';
import { bulkBarProps } from './blocks/bulk-bar.ts';
export * from './blocks/bulk-bar.ts';
import { importProps } from './blocks/import.ts';
export * from './blocks/import.ts';
import { weeklyGridProps } from './blocks/weekly-grid.ts';
export * from './blocks/weekly-grid.ts';
import { chooserProps } from './blocks/chooser.ts';
export * from './blocks/chooser.ts';
export * from './blocks/segmented.ts';
export * from './blocks/filter-panel.ts';
import { pageHeaderProps } from './blocks/page-header.ts';

export const SIZE_CLASSES = ['compact', 'medium', 'expanded', 'large', 'xlarge'] as const;
export type SizeClass = (typeof SIZE_CLASSES)[number];
/** Lower bound of each size class on the width available to the shell (ADR 012 point 4). */
export const SIZE_CLASS_MIN: Record<SizeClass, number> = { compact: 0, medium: 600, expanded: 840, large: 1200, xlarge: 1600 };
export const OVERRIDE_KEYS = ['span', 'order', 'hidden', 'variant', 'collapse', 'columns', 'density', 'sticky'] as const;
export const PRIMITIVES = ['stack', 'grid', 'split', 'tabs', 'region', 'repeat'] as const;
export type PrimitiveType = (typeof PRIMITIVES)[number];

export const NodeId = z.string().regex(/^[a-z][a-z0-9_]*$/, 'node id: lower snake case');
export const QueryId = z.string().regex(/^q\.[a-z0-9_.]+$/);
export const CommandId = z.string().regex(/^[a-z_]+\.[a-z_]+$/);
export const PageId = z.string().regex(/^page\.[a-z0-9_.]+$/);
export const BlockRef = z.string().regex(/^(plugin:)?[a-z][a-z0-9-]*@\d+$/);
export const Cel = z.string().min(1).max(500);

// ---- typed references (deny by default). Every prop that points at something access-controlled is
// declared with one of these, under its kind name. The compiler prunes and the validator checks every
// field declared this way, wherever it sits (props, fallbacks, actions, repeat templates, tabs, nav).
export const REF_KINDS = ['command', 'query', 'source', 'route', 'plugin', 'call'] as const;
export type RefKind = (typeof REF_KINDS)[number];
export const PluginId = z.string().regex(/^[a-z0-9-]+\.[a-z_]+$/);
export const CommandRef = CommandId.meta({ ref: 'command' });
export const QueryRef = QueryId.meta({ ref: 'query' });
export const RouteRef = PageId.meta({ ref: 'route' });
export const PluginRef = PluginId.meta({ ref: 'plugin' });
/** A declared module route a screen posts to, by the contract's name for it (`occurrences.edit`): its method, path,
 * action and entity come from the routes manifest, its input from `fixtures/core/calls.yaml`. Decided per role like a
 * command. */
export const CallId = z.string().regex(/^[a-z_]+\.[a-z_]+$/);
export const CallRef = CallId.meta({ ref: 'call' });
/** Free-key records (CEL argument bindings, label maps): their keys are names, never references. */
export const REF_FREE_KEYS = ['args', 'labels', 'tone_map', 'fields_meta'] as const;
/** A page data entry (`page.data.<name>`), checked as the query it runs. */
export const SourceRef = z.string().meta({ ref: 'source' });
export const Label = z.union([z.string(), z.object({ t: z.string() }).strict()]);
export type Label = z.infer<typeof Label>;
/** Argument bindings: CEL over the page scope (params, row, item, selection, view, form). */
export const Args = z.record(z.string(), z.string());

const Density = z.enum(['compact', 'comfortable', 'spacious']);
export const Override = z
  .object({
    span: z.number().int().min(1).max(12).optional(),
    order: z.number().int().min(-10).max(10).optional(),
    hidden: z.boolean().optional(),
    variant: z.string().max(32).optional(),
    collapse: z.enum(['stack', 'tabs', 'sheet', 'cards']).optional(),
    columns: z.number().int().min(1).max(12).optional(),
    density: Density.optional(),
    sticky: z.boolean().optional(),
  })
  .strict();
export type Override = z.infer<typeof Override>;
export const At = z.partialRecord(z.enum(SIZE_CLASSES), Override);
export type At = z.infer<typeof At>;
/** A value given per size class (mobile first, cascades upward) or once. */
export const PerClass = <T extends z.ZodTypeAny>(t: T) => z.union([t, z.partialRecord(z.enum(SIZE_CLASSES), t)]);

// ---- actions (2.9): a closed union, nothing else is allowed
export const CommandAction = z
  .object({
    command: CommandRef,
    args: Args.optional(),
    label: Label.optional(),
    confirm: z.object({ t: z.string(), danger: z.boolean().optional() }).strict().optional(),
    on_success: z.union([z.literal('refresh'), z.object({ route: RouteRef, args: Args.optional() }).strict()]).optional(),
    presentation: z.enum(['button', 'menu', 'swipe', 'fab']).optional(),
    show_if: Cel.optional(),
    /** One value asked before running (a select over a query's rows), sent as `field`. */
    input: z.object({ field: z.string(), query: QueryRef, value: z.string(), label: z.string(), prompt: Label.optional() }).strict().optional(),
    /** The command's inputs are asked in a form on a route (a dialog drawer): the button opens it, gated on the
     *  command's flag like any command action; the form runs the command. */
    form: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
  })
  .strict();
export const RouteAction = z.object({ route: RouteRef, args: Args.optional(), label: Label.optional(), show_if: Cel.optional() }).strict();
export const LinkAction = z.object({ link: z.string(), label: Label, show_if: Cel.optional() }).strict();
export const PluginAction = z.object({ plugin: PluginRef, args: Args.optional(), label: Label }).strict();
/** Opens the form (a dialog drawer on a route) that posts to a declared module route: shown only to whom may make the
 * call and open the form. */
export const CallAction = z.object({ call: CallRef, form: z.object({ route: RouteRef, args: Args.optional() }).strict(), label: Label.optional(), show_if: Cel.optional() }).strict();
export const Action = z.union([CommandAction, RouteAction, LinkAction, PluginAction, CallAction]);
export type Action = z.infer<typeof Action>;
export type CommandAction = z.infer<typeof CommandAction>;

// ---- query binding: either a page data entry (`source`) or a block-level query
const Binding = {
  source: SourceRef.optional(),
  query: QueryRef.optional(),
  args: Args.optional(),
};

// ---- block props (the 5 spike blocks + notice; map is catalogued but no renderer ships it)
const Column = z
  .object({
    field: z.string(),
    label: Label.optional(),
    format: z.string().optional(),
    sort: z.boolean().optional(),
    at: At.optional(),
    /** Cells (Phase 1): a second, muted line from another field of the row, and an icon registry name before the value. */
    secondary: z.string().optional(),
    icon: z.string().optional(),
  })
  .strict();
export const TableProps = z
  .object({
    ...Binding,
    title: Label.optional(),
    columns: z.array(z.union([z.string(), Column])).min(1).max(TABLE_MAX_COLUMNS),
    row_action: z.union([RouteAction, CommandAction]).optional(),
    row_actions: z.array(z.union([CommandAction, CallAction])).max(TABLE_MAX_ROW_ACTIONS).optional(),
    /** Row actions shown inline (0–8, default 3); the rest go into the row's overflow menu (block B2). */
    row_actions_inline: z.number().int().min(0).max(TABLE_MAX_ROW_ACTIONS).optional(),
    collapse: z.literal('cards').optional(),
    card: z.object({ title: z.string(), meta: z.array(z.string()).optional(), badge: z.string().optional() }).strict().optional(),
    empty: z.object({ label: Label, action: CommandAction.optional() }).strict().optional(),
    drag_source: z.object({ drop_on: NodeId, command: CommandRef, args: Args.optional() }).strict().optional(),
    density: Density.optional(),
    variant: z.enum(['default', 'checklist']).optional(),
    labels: z.record(z.string(), z.string()).optional(),
    /** Server-side list controls (records API): free-text search, filters, page size, export, list/cards toggle. */
    search: z.object({ label: Label.optional() }).strict().optional(),
    filters: z.array(z.object({ field: z.string(), label: Label.optional(), query: QueryRef.optional(), value: z.string().optional(), option_label: z.string().optional() }).strict()).max(20).optional(),
    page_size: z.number().int().min(5).max(100).optional(),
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
const DetailField = z.union([z.string(), z.object({ field: z.string(), label: Label.optional(), format: z.string().optional() }).strict()]);
export const DetailProps = z
  .object({
    ...Binding,
    variant: z.enum(['header', 'sections']).optional(),
    title: z.string().optional(),
    subtitle: z.array(z.string()).optional(),
    badges: z.array(z.object({ field: z.string(), tone_map: z.record(z.string(), z.enum(['success', 'warning', 'danger', 'neutral'])) }).strict()).optional(),
    /** `collapsed` (Phase 1): the section folds behind its heading, folded at first (`true`) or shown (`false`);
     * absent: not foldable. */
    sections: z.array(z.object({ label: Label, fields: z.array(DetailField), collapsed: z.boolean().optional() }).strict()).optional(),
    labels: z.record(z.string(), z.string()).optional(),
    /** Records API: the record's field naming its IANA zone; its times show as wall times there (else the reader's). */
    zone_field: z.string().optional(),
  })
  .strict();
export const FormField = z.union([
  z.string(),
  z
    .object({
      field: z.string(),
      label: Label.optional(),
      widget: z.string().optional(),
      show_if: Cel.optional(),
      requires: z.object({ client: z.array(BlockRef) }).strict().optional(),
      fallback: z.object({ widget: z.string(), label: Label.optional() }).strict().optional(),
      /** The generic ref-picker: a reference field is chosen by searching its target entity through `query` (a
       *  records list of the target, so the search runs under the caller's view of it) and shown by the target's
       *  display. Required for every `ref` field of a records form; checked against the blueprints. */
      picker: z.object({ query: QueryRef, placeholder: Label.optional() }).strict().optional(),
    })
    .strict(),
]);
export const FormProps = z
  .object({
    entity: z.string(),
    mode: z.enum(['create', 'edit', 'filter']),
    title: Label.optional(),
    command: CommandRef.optional(),
    args: Args.optional(),
    targets: z.array(NodeId).optional(),
    layout: z.array(z.object({ group: Label.optional(), columns: PerClass(z.number().int().min(1).max(4)).optional(), fields: z.array(FormField).min(1) }).strict()).min(1),
    autosave: z.enum(['draft', 'off']).optional(),
    submit_label: Label.optional(),
    /** Edit mode: the record to load (a query + args); validation rules come from the entity metadata. */
    record: z.object({ query: QueryRef, args: Args.optional() }).strict().optional(),
    /** Edit mode: the loaded record's field naming its IANA zone; timestamp inputs are wall times in that zone. */
    zone_field: z.string().optional(),
    on_success: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
  })
  .strict();
export const TileProps = z
  .object({
    ...Binding,
    label: Label,
    /** In a `repeat`, take the label from the item instead. */
    label_field: z.string().optional(),
    value: z.string(),
    format: z.enum(['integer', 'hours', 'currency', 'percent']).optional(),
    threshold: z.object({ warn: Cel.optional(), danger: Cel.optional() }).strict().optional(),
    route: RouteAction.optional(),
    /** Tiles (Phase 1): an icon registry name, a tone registry name for the tile's accent (a threshold that holds
     * wins), and a muted caption under the label. */
    icon: z.string().optional(),
    tone: z.string().optional(),
    caption: Label.optional(),
  })
  .strict();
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
/** What a `history` query reads: the kernel's trail entry (`GET /v1/history/{entity}/{id}`), the same for every entity. */
export const HISTORY_FIELDS = ['id', 'at', 'action', 'by_me', 'cause', 'from_state', 'to_state', 'inputs'] as const;
/** Filter operators and relative spans of the records API (docs/filters.md). Which apply to a field comes from
 * its kind in the blueprint, as the kernel computes it (`packs/<pack>/generated/filter-operators.json`, and the meta
 * at run time), never from the UI config. */
export const FILTER_OPS = ['eq', 'in', 'not_in', 'range', 'relative', 'is_empty', 'is_not_empty', 'contains'] as const;
export type FilterOp = (typeof FILTER_OPS)[number];
export const FILTER_SPANS = ['today', 'this_week', 'this_month', 'last_days', 'next_days'] as const;
/** One field offered by a filter bar: the field, its label, a subset of its operators, and for references the query
 * that lists the options (typed: walked by the access check like any query). */
const FilterBarField = z.union([
  z.string(),
  z
    .object({
      field: z.string(),
      label: Label.optional(),
      ops: z.array(z.enum(FILTER_OPS)).min(1).optional(),
      query: QueryRef.optional(),
      value: z.string().optional(),
      option_label: z.string().optional(),
    })
    .strict(),
]);
/** A filter bar over one or more tables of the page (`targets`): its state is their `filter` argument. A bar is sent
 * only with at least one of its targets (a principal who may not read the list gets no bar either). */
export const FilterBarProps = z
  .object({
    targets: z.array(NodeId).min(1).max(4),
    title: Label.optional(),
    fields: z.array(FilterBarField).min(1).max(8),
    /** Allow OR groups (an alternative term next to a term). */
    groups: z.boolean().optional(),
  })
  .strict();
/** Typed filter widgets over target tables (block B1): schema/src/blocks/filter-panel.ts. */
export const FilterPanelProps = filterPanelProps({ Label, QueryRef, NodeId });
/** Commands a table's selected rows take at once, as bulk jobs (block B3): schema/src/blocks/bulk-bar.ts. */
export const BulkBarProps = bulkBarProps({ Label, NodeId, CommandRef });
/** Rows in from a CSV file through one bulk create job (block B5): schema/src/blocks/import.ts. */
export const ImportProps = importProps({ Label, CommandRef, Args });
/** Weekly time windows of a list as a days x times grid (block B4): schema/src/blocks/weekly-grid.ts. */
export const WeeklyGridProps = weeklyGridProps({ Label, QueryRef, CommandRef, Args });
/** What to create, as a list of options each leading to one ref (block B6): schema/src/blocks/chooser.ts. */
export const ChooserProps = chooserProps({ Label, NodeId, RouteRef, CommandRef, CallRef, Args });
/** Saved views of the target table's entity: apply one (filter, columns, sort), save the current state. */
export const SavedViewsProps = z
  .object({
    targets: z.array(NodeId).length(1),
    title: Label.optional(),
    save: z.boolean().optional(),
  })
  .strict();
/** The history of one record (its trail, newest first): action, actor, state change and the command's inputs, all
 * labelled from the entity metadata. `query` is a tenant query of kind `history`. */
export const HistoryProps = z
  .object({
    query: QueryRef,
    args: Args.optional(),
    title: Label.optional(),
    /** Actions whose entries are shown (all when absent), e.g. only commands. */
    actions: z.array(z.string()).max(20).optional(),
  })
  .strict();
/** The agency's settings: every config key the tenant may set, its effective value, where it comes from (platform,
 * pack, agency) and whether this person may change it, as the settings API serves it. `query` is a tenant query of
 * kind `settings`: it is what Cedar decides, so a page with this block is linked only to whom may read the settings. */
export const SettingsProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
  })
  .strict();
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
    sources: z.record(z.string().regex(/^[a-z][a-z0-9_]*$/), z.object({ query: QueryRef, value: z.string(), label: z.string() }).strict()).optional(),
    /** Where a visible conflict links to (`conflict.id` and the like in `args`). */
    conflict_link: z.object({ route: RouteRef, args: Args.optional() }).strict().optional(),
  })
  .strict();
/** The staff directory: the people a tenant query of kind `directory` answers, searched by name, read-only. Cedar
 * decides the query like any other, so the block (and a page showing only it) reaches only whom may read it. */
export const DirectoryProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
  })
  .strict();
export const NoticeProps = z.object({ label: Label, tone: z.enum(['info', 'warning']).optional(), reason: z.object({ code: z.string(), params: z.record(z.string(), z.string()) }).optional() }).strict();
export const MapProps = z.object({ ...Binding, point: z.string(), label: z.string() }).strict();
/** A page's title, subtitle, icon and main actions: schema/src/blocks/page-header.ts. */
export const PageHeaderProps = pageHeaderProps({ Label });
/** Modes of a page as explicit routes: schema/src/blocks/mode-switch.ts. */
export const ModeSwitchProps = modeSwitchProps({ Label, RouteRef, Args });

export const BLOCK_PROPS: Record<string, z.ZodTypeAny> = {
  'table@2': TableProps,
  'table@1': TableProps,
  'detail@1': DetailProps,
  'form@2': FormProps,
  'form@1': FormProps,
  'tile@1': TileProps,
  'calendar@1': CalendarProps,
  'notice@1': NoticeProps,
  'map@1': MapProps,
  'filter-bar@1': FilterBarProps,
  'filter-panel@1': FilterPanelProps,
  'bulk-bar@1': BulkBarProps,
  'import@1': ImportProps,
  'weekly-grid@1': WeeklyGridProps,
  'chooser@1': ChooserProps,
  'saved-views@1': SavedViewsProps,
  'history@1': HistoryProps,
  'settings@1': SettingsProps,
  'route-form@1': RouteFormProps,
  'directory@1': DirectoryProps,
  'page-header@1': PageHeaderProps,
  'mode-switch@1': ModeSwitchProps,
};

/** Plugin block declaration (tenant.yaml `plugin_blocks`): every prop with its type; refs by kind name. */
export const PLUGIN_PROP_TYPES = ['string', 'label', 'number', 'boolean', 'action', ...REF_KINDS] as const;
export const PluginBlockDecl = z.object({ props: z.record(z.string().regex(/^[a-z][a-z0-9_]*$/), z.enum(PLUGIN_PROP_TYPES)) }).strict();
export function pluginBlockSchema(decl: { props: Record<string, string> }): z.ZodTypeAny {
  const ref: Record<string, z.ZodTypeAny> = { command: CommandRef, query: QueryRef, source: SourceRef, route: RouteRef, plugin: PluginRef, call: CallRef };
  const plain: Record<string, z.ZodTypeAny> = { string: z.string().max(500), label: Label, number: z.number(), boolean: z.boolean(), action: z.lazy(() => Action) };
  const shape: Record<string, z.ZodTypeAny> = {};
  for (const [name, type] of Object.entries(decl.props)) {
    const isRef = (REF_KINDS as readonly string[]).includes(type);
    if (isRef !== (REF_KINDS as readonly string[]).includes(name) || (isRef && name !== type))
      throw new Error(`plugin prop "${name}": a ref name must hold that ref kind, and a ref kind must use its ref name`);
    const t = isRef ? ref[type] : plain[type];
    if (!t) throw new Error(`plugin prop "${name}": unknown type ${type}`);
    shape[name] = t.optional();
  }
  return z.object(shape).strict();
}

/**
 * Fields of a schema, found by walking the zod definition: ref fields (with their kind) or, with
 * `plain`, scalar fields that are not refs. Records (free keys such as `args`) are not walked.
 */
export function refFields(schema: z.ZodTypeAny, o: { plain?: boolean } = {}): { name: string; path: string; kind: string }[] {
  const out: { name: string; path: string; kind: string }[] = [];
  const seen = new Set<unknown>();
  const metaOf = (t: any): string | undefined => (z.globalRegistry.get(t) as any)?.ref;
  const visit = (t: any, name: string, path: string) => {
    let kind: string | undefined;
    for (;;) {
      kind ??= metaOf(t);
      const d = t?._zod?.def;
      if (!d) return;
      if (d.type === 'optional' || d.type === 'nullable' || d.type === 'default' || d.type === 'readonly') t = d.innerType;
      else if (d.type === 'lazy') t = d.getter();
      else if (d.type === 'pipe') t = d.in;
      else break;
    }
    const d = t._zod.def;
    if (kind) {
      if (!o.plain) out.push({ name, path, kind });
      return;
    }
    if (seen.has(t)) return;
    if (d.type === 'object') {
      seen.add(t);
      for (const [k, v] of Object.entries<any>(d.shape)) visit(v, k, path ? `${path}.${k}` : k);
      seen.delete(t);
    } else if (d.type === 'array') visit(d.element, name, `${path}[]`);
    else if (d.type === 'union') for (const opt of d.options) visit(opt, name, path);
    else if (['string', 'number', 'boolean', 'enum', 'literal'].includes(d.type) && o.plain && name) out.push({ name, path, kind: d.type });
  };
  visit(schema, '', '');
  return out;
}

// ---- the node tree (model B)
const NodeCommon = {
  id: NodeId,
  at: At.optional(),
  show_if: Cel.optional(),
  span: PerClass(z.number().int().min(1).max(12)).optional(),
  order: z.number().int().optional(),
};
export type ConfigNode =
  | { type: 'stack'; id: string; gap?: number; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'grid'; id: string; gap?: number; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'split'; id: string; ratio?: string; labels?: { primary: Label; secondary: Label }; primary: ConfigNode[]; secondary: ConfigNode[]; [k: string]: unknown }
  | { type: 'tabs'; id: string; tabs: { id: string; label: Label; show_if?: string; children: ConfigNode[] }[]; [k: string]: unknown }
  | { type: 'region'; id: string; label: Label; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'repeat'; id: string; source: string; max?: number; template: ConfigNode; [k: string]: unknown }
  | { type: 'block'; id: string; block: string; props: Record<string, unknown>; actions?: Action[]; requires?: { client: string[] }; fallback?: { block: string; props: Record<string, unknown> }; [k: string]: unknown };

export const Node: z.ZodType<ConfigNode> = z.lazy(() =>
  z.discriminatedUnion('type', [
    z.object({ type: z.literal('stack'), ...NodeCommon, gap: z.number().int().min(0).max(8).optional(), children: z.array(Node) }).strict(),
    z.object({ type: z.literal('grid'), ...NodeCommon, gap: z.number().int().min(0).max(8).optional(), children: z.array(Node) }).strict(),
    z
      .object({
        type: z.literal('split'),
        ...NodeCommon,
        ratio: z.string().regex(/^\d+\/\d+$/).optional(),
        labels: z.object({ primary: Label, secondary: Label }).strict().optional(),
        primary: z.array(Node),
        secondary: z.array(Node),
      })
      .strict(),
    z
      .object({
        type: z.literal('tabs'),
        ...NodeCommon,
        tabs: z.array(z.object({ id: NodeId, label: Label, show_if: Cel.optional(), children: z.array(Node) }).strict()).min(1).max(12),
      })
      .strict(),
    z
      .object({
        type: z.literal('region'),
        ...NodeCommon,
        label: Label,
        children: z.array(Node),
        /** A drawer over the page, open while the route argument `open_on` is set; closing goes to `close`. */
        drawer: z.object({ open_on: z.string(), close: RouteAction }).strict().optional(),
      })
      .strict(),
    z.object({ type: z.literal('repeat'), ...NodeCommon, source: z.string(), max: z.number().int().min(1).max(50).optional(), template: Node }).strict(),
    z
      .object({
        type: z.literal('block'),
        ...NodeCommon,
        block: BlockRef,
        props: z.record(z.string(), z.unknown()),
        actions: z.array(Action).max(6).optional(),
        requires: z.object({ client: z.array(BlockRef) }).strict().optional(),
        fallback: z.object({ block: BlockRef, props: z.record(z.string(), z.unknown()) }).strict().optional(),
      })
      .strict(),
  ]),
) as z.ZodType<ConfigNode>;

export const PatchOp = z.union([
  z.object({ set: z.object({ node: NodeId }).catchall(z.unknown()) }).strict(),
  z.object({ add: z.object({ after: NodeId.optional(), before: NodeId.optional(), into: NodeId.optional(), node: Node }).strict() }).strict(),
  z.object({ remove: z.object({ node: NodeId }).strict() }).strict(),
]);
export type PatchOp = z.infer<typeof PatchOp>;

export const Page = z
  .object({
    format: z.literal('ui/1'),
    id: PageId,
    route: z.string(),
    title: Label,
    params: z.record(z.string(), z.object({ type: z.string() })).optional(),
    preset: z.string().optional(),
    patch: z.array(PatchOp).optional(),
    data: z.record(z.string(), z.object({ query: QueryId, args: Args.optional() }).strict()).optional(),
    layout: Node.optional(),
  })
  .strict();
export type Page = z.infer<typeof Page>;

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
            icon: z.string(),
            route: RouteRef.optional(),
            args: Args.optional(),
            href: z.string().optional(),
            kind: z.enum(['route', 'link']).optional(),
            requires_query: QueryId.optional(),
            show_if: Cel.optional(),
            group: z.string().optional(),
          })
          .strict(),
      )
      .min(1)
      .max(12),
    groups: z.array(z.object({ id: z.string(), label: Label, collapsed: z.boolean().optional() }).strict()).optional(),
    quick_actions: z.array(CommandAction).max(3).optional(),
  })
  .strict();
export type Navigation = z.infer<typeof Navigation>;

export const Screens = z
  .object({
    format: z.literal('ui/1'),
    home: PageId,
    routes: z.record(PageId, z.object({ variants: z.array(z.object({ when: Cel.optional(), page: PageId }).strict()).min(1) }).strict()),
  })
  .strict();
export type Screens = z.infer<typeof Screens>;

export const ThemeOverlay = z
  .object({
    format: z.literal('ui/1'),
    extends: z.string().optional(),
    set: z.record(z.string(), z.unknown()),
    /** `auto`: the client follows the device's light/dark preference (prefers-color-scheme). */
    defaults: z.object({ scheme: z.enum(['auto', 'light', 'dark', 'high-contrast']), density: Density }).strict(),
  })
  .strict();
export type ThemeOverlay = z.infer<typeof ThemeOverlay>;

/**
 * A pack's design tokens (`packs/<pack>/ui/theme.yaml`): values for core token names, a base and per-scheme values.
 * Order per (scheme, density): core defaults, pack base, the scheme layer (the pack's own values for that scheme, or
 * else the core resolver's), the agency overlay, density. A pack never adds a name (`ui.theme.unknown_token`).
 */
export const PackTheme = z
  .object({
    format: z.literal('theme/1'),
    set: z.record(z.string(), z.unknown()),
    schemes: z.partialRecord(z.enum(['light', 'dark', 'high-contrast']), z.record(z.string(), z.unknown())).default({}),
  })
  .strict();
export type PackTheme = z.infer<typeof PackTheme>;

export const Tenant = z
  .object({
    format: z.literal('ui/1'),
    tenant: z.string(),
    name: z.string(),
    locales: z.array(z.string()).min(1),
    roles: z.array(z.string()).min(1),
    role_sets: z.array(z.array(z.string()).min(1)),
    /** The pack the agency runs (`packs/<pack>/`): its theme is the base under the agency's overlay. */
    pack: z.string().regex(/^[a-z][a-z0-9_-]*$/).optional(),
    link_hosts: z.array(z.string()).default([]),
    clients: z.object({ min_version: z.record(z.string(), z.string()) }).strict(),
    queries: z.record(
      QueryId,
      z.object({ entity: z.string(), fields: z.array(z.string()), params: z.record(z.string(), z.string()).optional(), kind: z.enum(['list', 'one', 'count', 'history', 'settings', 'directory']).optional(), args: Args.optional() }).strict(),
    ),
    /** Where data comes from: the spike's mock API or the kernel's generic records API. */
    api: z.enum(['mock', 'records']).optional(),
    /**
     * The modules switched on for the tenant (the kernel's `modules.enabled` value, gap 4). Queries and commands on
     * an entity of a module that is off, and blocks such a module provides, are pruned. Absent: none is on.
     */
    modules: z.array(z.string()).default([]),
    commands: z.array(CommandId),
    plugins: z.array(PluginId).default([]),
    /** Declared module routes the tenant's screens may post to (`fixtures/core/calls.yaml`). */
    calls: z.array(CallId).default([]),
    plugin_blocks: z.record(z.string().regex(/^plugin:[a-z][a-z0-9-]*@\d+$/), PluginBlockDecl).default({}),
  })
  .strict();
export type Tenant = z.infer<typeof Tenant>;

/** Client capability manifest (ADR 012 amendment 26 Nov): what a build can render. */
export const ClientManifest = z
  .object({
    id: z.string(),
    platform: z.enum(['web', 'ios', 'android']),
    app_version: z.string(),
    ui_format: z.tuple([z.number(), z.number()]),
    blocks: z.array(BlockRef),
    widgets: z.array(BlockRef),
    native: z.array(z.string()).default([]),
  })
  .strict();
export type ClientManifest = z.infer<typeof ClientManifest>;

// ---------------------------------------------------------------------------------------------
// Compiled screen document (`screen/1`): what clients receive. Labels are resolved for the locale,
// `at:` overrides are resolved for the size class, pruned nodes are gone.
export type ReasonCode = { code: string; params: Record<string, string> };
export type DocAction =
  | { kind: 'command'; command: string; args?: Record<string, string>; label: string; confirm?: { text: string; danger?: boolean }; presentation?: string; on_success?: unknown; show_if?: string; form?: { route: string; args?: Record<string, string> } }
  | { kind: 'route'; route: string; args?: Record<string, string>; label?: string; show_if?: string; call?: string }
  | { kind: 'link'; href: string; label: string }
  | { kind: 'plugin'; plugin: string; args?: Record<string, string>; label: string };
export type DocNode =
  | { type: 'stack'; id: string; gap: number; children: DocNode[] }
  | { type: 'grid'; id: string; gap: number; children: (DocNode & { span: number })[] }
  | { type: 'split'; id: string; ratio: [number, number]; collapse?: 'stack' | 'tabs'; labels: { primary: string; secondary: string }; primary: DocNode[]; secondary: DocNode[] }
  | { type: 'tabs'; id: string; variant?: string; tabs: { id: string; label: string; children: DocNode[] }[] }
  | { type: 'region'; id: string; label: string; collapse?: 'sheet'; drawer?: { open_on: string; close: DocAction }; children: DocNode[] }
  | { type: 'repeat'; id: string; source: string; max: number; template: DocNode }
  | { type: 'block'; id: string; block: string; props: Record<string, any>; actions: DocAction[]; variant?: string; density?: string; show_if?: string; fallback_of?: string };
export type DocNavItem = { id: string; label: string; icon: string; route?: string; args?: Record<string, string>; href?: string; group?: string };
export type ScreenDoc = {
  format: 'screen/1';
  kind: 'screen';
  tenant: string;
  page: string;
  route: string;
  title: string;
  key: { bundle: string; roles: string[]; size_class: SizeClass; client: string; caps: string; locale: string };
  theme: { scheme: string; density: string; ref: string };
  nav: { pattern: 'bottom-tabs' | 'rail' | 'sidebar'; items: DocNavItem[]; more: DocNavItem[]; groups: { id: string; label: string; collapsed?: boolean }[]; quick_actions: DocAction[] };
  data: Record<string, { query: string; args?: Record<string, string> }>;
  root: DocNode;
  fallbacks: { node: string; from: string; to: string; reason: ReasonCode }[];
  strings: Record<string, string>;
  /** Each declared module route the document still names (after pruning): how to post to it and its input. */
  calls?: Record<string, DocCall>;
};
/** One input of a module route's request body. `only_if`: shown and sent only while another input has one of these values. */
export type CallInput = { name: string; type: 'choice' | 'date' | 'time' | 'datetime' | 'int' | 'text' | 'ref'; required?: boolean; options?: string[]; only_if?: Record<string, string[]> };
/**
 * `at`: the input a refusal is about, by reason code, for the reasons that name none. `preview`: the routes manifest
 * marks the route as honouring `?dry_run=true` (never sent otherwise). `affects`: the key of the answer's list of the
 * records the write makes or changes (a preview shows how many and the last one's start). `conflicts`: the reason code
 * whose `conflicts` (visible ones) and `hidden` (a count) params list clashing records.
 */
export type DocCall = { method: string; path: string; input: CallInput[]; at?: Record<string, string>; preview?: boolean; affects?: string; conflicts?: string };
export type UpdateRequiredDoc = { format: 'screen/1'; kind: 'update_required'; tenant: string; reason: ReasonCode; text: string };

/** The route a renderer asks for when the address names none: the tenant's home (`screens.home`, or its variants
 *  when `screens.routes` declares this route). */
export const HOME_ROUTE = 'page.home';
