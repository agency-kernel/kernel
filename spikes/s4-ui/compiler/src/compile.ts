// Tenant config → screen document per (role set, size class, client capabilities, locale).
// Spike in TypeScript; production compiles in the Rust kernel with the same rules.
import { createHash } from 'node:crypto';
import { gzipSync } from 'node:zlib';
import type { FormReader, ClientManifest, DocAction, DocCall, DocNavItem, DocNode, ReasonCode, ScreenDoc, SizeClass, UpdateRequiredDoc } from '@s4/schema';
import { Action, NodeAction, platformOf, variantFor, BLOCK_PROPS, DENY, TILE_SIZES, TILE_SPANS, type DocPersonal, type PersonalConfig, Navigation, Page, pluginBlockSchema, REF_FREE_KEYS, REF_KINDS, REPEAT_ITEM, SCOPE_ROOTS, type RefKind, HOME_ROUTE, walkValue, type WalkHooks } from '@s4/schema';
import { z } from 'zod';
import { cascade, celBool, celRoots, COMPILE_TIME_ROOTS, decide, interpolate, overlayStrings, principalFor, type Principal } from '@s4/runtime';
import { expandPage } from './overlay.ts';
import { layersOf } from './look.ts';
import { sizesOf } from './tokens.ts';
import type { Core, TenantFiles } from './load.ts';
import { readsQuery } from './reads.ts';
import { Reach, type Reachable } from './reachable.ts';

export type Bundle = {
  core: Core;
  files: TenantFiles;
  pages: Record<string, any>;
  strings: Record<string, Record<string, string>>;
  hash: string;
};

export function buildBundle(core: Core, files: TenantFiles): { bundle: Bundle; errors: ReasonCode[] } {
  const errors: ReasonCode[] = [];
  const pages: Record<string, any> = {};
  for (const [id, p] of Object.entries(files.pages)) pages[id] = expandPage(p, core.presets, errors);
  // G-PCW-11: a figure's query says what it measures, from the pack: the app reads a missing category by it
  for (const q of Object.values<any>(files.tenant.queries ?? {}))
    if (q?.kind === 'metric') {
      delete q.measure;
      const m = core.records?.[q.entity]?.metrics ?? {};
      if (typeof q.metric === 'string' && Object.hasOwn(m, q.metric)) q.measure = m[q.metric].measure;
    }
  const strings: Record<string, Record<string, string>> = {};
  // a tenant's count text without its singular keeps its own wording for one too (overlayStrings)
  for (const l of files.tenant.locales) strings[l] = overlayStrings(core.i18n[l] ?? {}, files.i18n[l] ?? {});
  const hash = createHash('sha256')
    .update(JSON.stringify({ t: files.tenant, th: files.theme, pt: files.packTheme, n: files.navigation, s: files.screens, p: pages, i: files.i18n }))
    .digest('hex')
    .slice(0, 12);
  return { bundle: { core, files, pages, strings, hash }, errors };
}

export type Selection = { roles: string[]; size: SizeClass; client: ClientManifest; locale: string; route: string };
export type CompileOptions = {
  /** Security property test: drop every show_if / when (presentation rules) before compiling. */
  stripPresentationRules?: boolean;
  /**
   * Test-only mutations for the security test's own check (it must go red): `allow_all` answers yes to
   * every access question; `skip_prop_walk` checks only a block's top-level binding, not nested refs;
   * `skip_target_binding` keeps controls (filter bar, saved views) whose target tables were pruned;
   * `ignore_modules` keeps what modules that are off provide.
   */
  unsafeMutation?: 'allow_all' | 'skip_prop_walk' | 'skip_target_binding' | 'ignore_modules';
  /** Many documents of one bundle: which pages each principal may open, kept from one to the next (reachable.ts). */
  reachable?: Reachable;
};

// Compiled documents name every reference under its kind (the schema fitness test holds every reference prop to
// that), so whether a compiled subtree still binds anything can be read from its keys.
const REF_KEYS = new Set<string>(REF_KINDS);
const FREE = new Set<string>(REF_FREE_KEYS);
const ACTIONS = z.array(Action);

/** A client-time rule (form, row, item, ...) where the compiler cannot evaluate it and no renderer does. */
export class ClientRuleNotAllowed extends Error {
  constructor(readonly where: string, readonly expr: string) {
    super(`client-time rule not allowed on ${where}: ${expr}`);
  }
}

/** Props schema of a block: core catalogue, or the tenant's plugin block declaration. None → not renderable. */
export function blockSchema(b: Bundle, block: string): z.ZodTypeAny | null {
  if (BLOCK_PROPS[block]) return BLOCK_PROPS[block];
  const decl = b.files.tenant.plugin_blocks?.[block];
  if (!decl) return null;
  try {
    return pluginBlockSchema(decl);
  } catch {
    return null;
  }
}

/** Does a compiled subtree hold anything access-controlled (a binding or an action the principal kept)? Free-key maps
 * (the `map` role; REF_FREE_KEYS, held to the schema by the fitness test) are skipped: their entries are never refs. */
function hasBinding(v: any): boolean {
  if (Array.isArray(v)) return v.some(hasBinding);
  // a node's `actions` count: a page whose only usable part is a header's command is worth linking
  if (v && typeof v === 'object') return Object.entries(v).some(([k, x]) => (typeof x === 'string' ? REF_KEYS.has(k) && k !== 'route' : !FREE.has(k) && hasBinding(x)));
  return false;
}

/** The tree without its `query` references to `personal` queries: those every member reads about themselves (kind
 * inbox). Binding one says nothing about whether the page is meant for this principal, so it must not make a page
 * worth linking (as static content does not). */
function withoutPersonal(v: any, personal: ReadonlySet<string>): any {
  if (personal.size === 0) return v;
  if (Array.isArray(v)) return v.map((x) => withoutPersonal(x, personal));
  if (!v || typeof v !== 'object') return v;
  return Object.fromEntries(Object.entries(v).filter(([k, x]) => !(k === 'query' && typeof x === 'string' && personal.has(x))).map(([k, x]) => [k, withoutPersonal(x, personal)]));
}

function semverLt(a: string, b: string): boolean {
  const pa = a.split('.').map(Number);
  const pb = b.split('.').map(Number);
  for (let i = 0; i < 3; i++) if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) < (pb[i] ?? 0);
  return false;
}

/**
 * `at:` overrides apply to the size class they name only (the Brightpath example lists every class it hides);
 * per-class values such as `span: {compact: 12, expanded: 3}` cascade upward, mobile first.
 */
function overridesAt(at: any, sc: SizeClass): Record<string, any> {
  return at?.[sc] ? { ...at[sc] } : {};
}

function isLabel(v: any): v is { t: string } {
  return v && typeof v === 'object' && !Array.isArray(v) && Object.keys(v).length === 1 && typeof v.t === 'string';
}

/** The answers kept for this principal; none for a compile that drops rules, whose answers are not theirs. */
function keptFor(sel: Omit<Selection, 'route'>, o: CompileOptions) {
  if (!o.reachable || o.stripPresentationRules || o.unsafeMutation) return undefined;
  const who = JSON.stringify([sel.roles, sel.size, sel.client.id, sel.locale]);
  if (!o.reachable.has(who)) o.reachable.set(who, new Map());
  return o.reachable.get(who);
}

export class Compiler {
  private readonly reach: Reach;
  readonly principal: Principal;
  readonly fallbacks: ScreenDoc['fallbacks'] = [];
  readonly pruned: { node: string; reason: string }[] = [];
  /** Entities and blocks of the modules that are off for this tenant (gap 4): never sent, whatever the roles. */
  private readonly off: { entities: Set<string>; blocks: Set<string> };

  constructor(
    readonly b: Bundle,
    readonly sel: Omit<Selection, 'route'>,
    readonly opts: CompileOptions = {},
  ) {
    this.principal = principalFor(b.files.cedar, sel.roles);
    this.reach = new Reach(keptFor(sel, opts));
    const on = new Set<string>(b.files.tenant.modules ?? []);
    const offMods = Object.values(b.core.modules ?? {}).filter((m) => !on.has(m.id));
    this.off = { entities: new Set(offMods.flatMap((m) => m.entities)), blocks: new Set(offMods.flatMap((m) => m.blocks)) };
  }

  get strings() {
    return this.b.strings[this.sel.locale] ?? {};
  }
  t(v: any): string {
    if (typeof v === 'string') return v;
    if (isLabel(v)) return this.strings[v.t] ?? v.t;
    return '';
  }
  /** k-dashboard-personal: a personal grid as the reader gets it. The hideable tiles and the standard are cut to the
   *  tiles the reader sees (`seen`); the standard is the first one, in the page's order, of a role the reader holds. */
  personalGrid(p: PersonalConfig, seen: string[]): DocPersonal {
    const has = new Set(seen);
    const role = Object.keys(p.standard ?? {}).find((r) => this.sel.roles.includes(r));
    const standard = role ? p.standard![role].filter((t) => has.has(t.id)) : null;
    const spans = Object.fromEntries(TILE_SIZES.map((z) => [z, TILE_SPANS[z][this.sel.size]])) as DocPersonal['spans'];
    return { hideable: (p.hideable ?? []).filter((id) => has.has(id)), spans, standard };
  }
  /** The reader's roles in plain words (G-PCC #380): the labels `roles` declares for the roles this document is
   *  compiled for (already localised by the walk: they are labels; none is empty, validate.ts), in the order
   *  declared, joined; '' without `roles`. */
  roleText(roles: Record<string, unknown> | undefined): string {
    return Object.entries(roles ?? {})
      .filter(([r]) => this.sel.roles.includes(r))
      .map(([, l]) => String(l))
      .join(', ');
  }
  /**
   * The one walk (schema/src/walk.ts) with this principal's answers: every reference the schema declares is checked
   * (Cedar, modules, reachability), every label is localised. Returns the pruned value, or DENY.
   */
  walk(schema: z.ZodTypeAny, value: unknown, o: { refs?: boolean } = {}): any {
    const hooks: WalkHooks = { label: (v) => this.t(v) };
    if (o.refs !== false) hooks.ref = (kind, id) => this.refAllowed(kind, id);
    return walkValue(schema, value, hooks);
  }
  celCtx() {
    const c = this.sel.client;
    return { principal: this.principal, client: { id: c.id, platform: c.platform, form: this.sel.size === 'compact' ? 'phone' : this.sel.size === 'medium' || this.sel.size === 'expanded' ? 'tablet' : 'desktop' } };
  }
  /** Whom a form's variants are chosen for: the roles are the principal's, never a claim of the client. */
  private reader(): FormReader {
    return { roles: this.sel.roles, platform: platformOf(this.sel.client.platform) };
  }
  /** A form's props as this reader gets them, `null` when nothing of it is theirs; any other block's as they are. Props
   *  that do not match their schema are left alone: they are refused below. */
  private variant(block: string, props: any): any {
    if (!block.startsWith('form@') || !blockSchema(this.b, block)?.safeParse(props).success) return props;
    const mine = variantFor(props, this.opts.stripPresentationRules ? null : this.reader());
    return mine.layout.length ? mine : null;
  }
  /** Presentation rule: compile-time when it only reads principal/client; otherwise left for the client. */
  showIf(expr: string | undefined): boolean | 'client' {
    if (!expr || this.opts.stripPresentationRules) return true;
    const roots = celRoots(expr);
    if ([...roots].every((r) => COMPILE_TIME_ROOTS.has(r))) return celBool(expr, this.celCtx());
    return 'client';
  }
  /** Where only compile-time rules are allowed (nodes, tabs, nav, screen variants): never dropped silently. */
  staticIf(expr: string | undefined, where: string): boolean {
    const v = this.showIf(expr);
    if (v === 'client') throw new ClientRuleNotAllowed(where, expr!);
    return v;
  }
  private get allowAll() {
    return this.opts.unsafeMutation === 'allow_all';
  }
  /** Is the entity provided by a module that is off for the tenant? */
  entityOff(entity: string | undefined): boolean {
    return entity !== undefined && this.off.entities.has(entity) && this.opts.unsafeMutation !== 'ignore_modules';
  }
  /** Is the block (`name@version`, or its name) provided by a module that is off for the tenant? */
  blockOff(block: string): boolean {
    return (this.off.blocks.has(block) || this.off.blocks.has(block.split('@')[0])) && this.opts.unsafeMutation !== 'ignore_modules';
  }
  canQuery(q: string) {
    if (this.allowAll) return true;
    if (this.entityOff(this.b.files.tenant.queries?.[q]?.entity)) return false;
    return decide(this.b.files.cedar, this.sel.roles, 'query', q);
  }
  canCommand(c: string) {
    if (this.allowAll) return true;
    if (this.entityOff(c.split('.')[0])) return false;
    return decide(this.b.files.cedar, this.sel.roles, 'command', c);
  }
  /** A declared module route: the routes manifest has it, the tenant declares it, its entity's module is on, and
   * Cedar lets one of the roles make it. */
  canCall(id: string) {
    if (this.allowAll) return true;
    const d = this.b.core.calls?.[id];
    if (!d?.declared || !(this.b.files.tenant.calls ?? []).includes(id)) return false;
    if (this.entityOff(d.entity ?? undefined)) return false;
    return decide(this.b.files.cedar, this.sel.roles, 'call', id);
  }
  canPlugin(p: string) {
    return this.allowAll || decide(this.b.files.cedar, this.sel.roles, 'plugin', p);
  }
  canSource(src: string) {
    const d = this.page?.data?.[src];
    return !!d && this.canQuery(d.query);
  }
  refAllowed(kind: RefKind, id: string): boolean {
    switch (kind) {
      case 'query':
        return this.canQuery(id);
      case 'command':
        return this.canCommand(id);
      case 'plugin':
        return this.canPlugin(id);
      case 'source':
        return this.canSource(id);
      case 'route':
        return this.routeOk(id);
      case 'call':
        return this.canCall(id);
      case 'asset':
        return true; // a file the pack ships (path-checked by the loader): brand, not access
      case 'binding':
        return this.bindingOk(id);
    }
  }
  /**
   * A records form that lost a field the record cannot do without (not nullable in the blueprint, and not given by
   * `values`) to the walk, a ref field whose picker the principal may not search: the form could only submit without
   * it, so it is not sent.
   */
  lostRequiredField(before: any, after: any): boolean {
    const rc = this.b.core.records?.[before.entity];
    if (!rc || before.mode === 'filter') return false;
    const names = (p: any) => new Set<string>((p.layout ?? []).flatMap((g: any) => g.fields ?? []).map((f: any) => (typeof f === 'string' ? f : f.field)));
    const kept = names(after);
    const given = new Set(Object.keys(after.values ?? {}));
    return [...names(before)].some((f) => !kept.has(f) && !given.has(f) && rc.fields?.[f]?.nullable === false);
  }
  /** The form whose props are being walked: its record is the row a `row.<field>` binding reads. */
  private formProps: any = null;
  /** The query whose rows the repeat being compiled renders (one the reader may run, or it is not compiled): an `item.<field>` binding reads one of them. */
  private itemQuery: string | null = null;
  /**
   * A form value (`values`, G26) is a read: `params.<name>` reads the route, so the page must declare the parameter;
   * `row.<field>` reads the form's record, so the principal must be allowed its query and the query must return the
   * field; `<data>.<field>` reads the page's record (G81): a page data entry reading one record, which the principal
   * must be allowed and which must return the field; a quoted literal reads nothing. Anything else is denied (deny by
   * default).
   */
  bindingOk(v: string): boolean {
    if (/^"[^"]*"$|^'[^']*'$/.test(v)) return true;
    const [root, name, ...rest] = v.split('.');
    if (rest.length || !name) return false;
    if (root === 'params') return !!this.page?.params && Object.hasOwn(this.page.params, name);
    if (root === 'row') {
      const q = this.formProps?.record?.query;
      return typeof q === 'string' && this.canQuery(q) && (this.b.files.tenant.queries?.[q]?.fields ?? []).includes(name);
    }
    if (root === REPEAT_ITEM) return this.itemQuery !== null && (this.b.files.tenant.queries?.[this.itemQuery]?.fields ?? []).includes(name);
    return this.recordFieldOk(root, name);
  }
  /** Whether `<data>.<field>` reads a field of the page's record: `data` a page data entry (not a scope root) whose
   *  query reads one record, which the principal may read, and which returns `field`. */
  recordFieldOk(data: string, field: string): boolean {
    if ((SCOPE_ROOTS as readonly string[]).includes(data)) return false;
    const d = this.page?.data && Object.hasOwn(this.page.data, data) ? this.page.data[data] : undefined;
    const q = typeof d?.query === 'string' ? this.b.files.tenant.queries?.[d.query] : undefined;
    return !!q && q.kind === 'one' && this.canQuery(d.query) && (q.fields ?? []).includes(field);
  }
  resolveRoute(route: string): string {
    const r = this.b.files.screens.routes?.[route];
    // no route in the address: the tenant's landing page for this principal
    if (!r && route === HOME_ROUTE) return this.landing();
    if (!r) return route;
    for (const v of r.variants) {
      if (this.staticIf(v.when, `screens.${route}`)) return v.page;
    }
    return r.variants[r.variants.length - 1].page;
  }

  /**
   * Where a principal lands with no route in the address (G12): the declared home (`screens.home`, through its own
   * screen variants) when it shows this principal something it may read, else the first navigation item that does,
   * else the declared home anyway (a page that says there is nothing for them), else the first page. Never a page
   * that does not exist.
   */
  landing(): string {
    if (this.deciding) this.reach.rests('undecided');
    if (this.landed !== undefined) return this.landed;
    this.deciding = true;
    this.landed = Object.keys(this.b.pages)[0] ?? HOME_ROUTE; // while deciding: no loop through a nav link home
    const home = this.b.files.screens.home;
    const declared = home && home !== HOME_ROUTE ? this.resolveRoute(home) : null;
    const known = (page: string | null): page is string => !!page && page in this.b.pages;
    const navRoutes = (this.b.files.navigation?.items ?? []).map((i: any) => i.route).filter((x: unknown): x is string => typeof x === 'string' && x !== HOME_ROUTE);
    const firstReadable = [home, ...navRoutes].find((rt) => rt && rt !== HOME_ROUTE && known(this.resolveRoute(rt)) && this.routeOk(rt));
    this.landed = firstReadable ? this.resolveRoute(firstReadable) : known(declared) ? declared : this.landed;
    this.deciding = false;
    return this.landed;
  }
  private landed: string | undefined;
  private deciding = false;

  /**
   * A route is reachable when its page still shows this principal something access-controlled: a block
   * bound to data it may read or a command it may run. Static content alone (a filter form, a notice)
   * does not make a page worth linking.
   */
  routeOk(route: string): boolean {
    if (this.allowAll) return true;
    const page = this.resolveRoute(route);
    return this.reach.ok(page, () => {
      const p = this.b.pages[page];
      const resolved = p ? this.resolvePage(p, { record: false }) : null;
      // a page is worth linking when its tree still holds something this principal may use: a binding, or an action
      // (a page header's included) it may run
      return !!resolved && !!resolved.root && hasBinding(withoutPersonal(resolved.root, this.personal));
    });
  }

  /**
   * The document form of an action the walk already pruned (every reference in it allowed for this principal, an
   * essential part denied taking the action with it): its kind, label and client-time rule. No access check here.
   */
  action(a: any): DocAction | null {
    // deny by default: only the closed action union (a block node's own actions may also read blocks again)
    if (!a || !(a.refresh ? NodeAction : Action).safeParse(a).success) return null;
    const vis = this.showIf(a.show_if);
    if (vis === false) return null;
    const client_if = vis === 'client' ? { show_if: a.show_if } : {};
    if (a.command)
      return {
        kind: 'command',
        command: a.command,
        ...(a.args ? { args: a.args } : {}),
        label: a.label ? this.t(a.label) : (this.strings[`command.${a.command}`] ?? a.command),
        ...(a.confirm ? { confirm: { text: this.t({ t: a.confirm.t }), ...(a.confirm.danger ? { danger: true } : {}) } } : {}),
        ...(a.presentation ? { presentation: a.presentation } : {}),
        ...look(a),
        ...(a.on_success ? { on_success: a.on_success } : {}),
        ...(a.form ? { form: a.form } : {}),
        ...(a.input ? { input: a.input } : {}),
        ...(a.when_unavailable === 'hide' ? { when_unavailable: 'hide' as const } : {}),
        ...client_if,
      };
    if (a.link_from) {
      // the URL is the server's, per record: only a GET route, and only for a tenant that lists where links may go
      const hosts: string[] = this.b.files.tenant.link_hosts ?? [];
      if (this.b.core.calls?.[a.call]?.method !== 'GET' || hosts.length === 0) return null;
      if (a.offered && this.b.core.calls?.[a.offered.call]?.method !== 'GET') return null;
      return { kind: 'link_from', call: a.call, field: a.link_from, ...(a.offered ? { offered: a.offered } : {}), ...(a.args ? { args: a.args } : {}), hosts: [...hosts], label: this.t(a.label), ...client_if };
    }
    // the form is a route like any other; the call it posts to stays named on the action (pruning, labels)
    if (a.call) return { kind: 'route', route: a.form.route, ...(a.form.args ? { args: a.form.args } : {}), label: a.label ? this.t(a.label) : (this.strings[`call.${a.call}`] ?? a.call), call: a.call, ...look(a), ...client_if };
    if (a.route) return { kind: 'route', route: a.route, ...(a.args ? { args: a.args } : {}), ...(a.label ? { label: this.t(a.label) } : {}), ...look(a), ...client_if };
    // G-PCL-25: a link's client-side show_if goes with it, as every other action's does
    if (a.link) return { kind: 'link', href: a.link, label: this.t(a.label), ...client_if };
    if (a.plugin) return { kind: 'plugin', plugin: a.plugin, ...(a.args ? { args: a.args } : {}), label: this.t(a.label) };
    // k-list-refresh: its targets are narrowed to the blocks this principal gets once the tree is resolved (bindControls)
    if (a.refresh) return { kind: 'refresh', nodes: [...a.refresh], label: this.t(a.label), ...look(a), ...client_if };
    return null;
  }

  /** Actions not yet walked (a block's fallback-free list, the navigation's): walked, then converted. */
  actions(list: unknown): DocAction[] {
    const w = this.walk(ACTIONS, list ?? []);
    return (w === DENY ? [] : (w as any[])).map((a) => this.action(a)).filter((a): a is DocAction => !!a);
  }

  private page: any;
  private record = true;
  /** Queries that answer only the signed-in member's own data (kind `inbox`): they make no page worth showing. */
  private get personal(): ReadonlySet<string> {
    return (this.personalMemo ??= new Set(Object.entries<any>(this.b.files.tenant.queries ?? {}).filter(([, q]) => q?.kind === 'inbox').map(([id]) => id)));
  }
  private personalMemo?: ReadonlySet<string>;

  /**
   * A page for this principal: the authored page walked once (every reference its tree and data name is
   * checked, every label localised; nodes, actions, drawers and data entries the principal may not use are gone),
   * then laid out for the size class and client.
   */
  resolvePage(page: any, o: { record: boolean } = { record: true }): { root: DocNode | null } {
    const prevPage = this.page;
    const prevRecord = this.record;
    this.page = page; // page data entries (`source` refs) are checked against the authored page
    this.record = o.record;
    try {
      const walked = this.walk(Page, page);
      if (walked === DENY) return { root: null };
      this.page = walked;
      const tree = walked.layout ? this.node(walked.layout) : null;
      // The signed-in member's own data (their inbox) rides on a page; it does not stand alone: a page left with
      // nothing else this principal may use (its module off, the rest denied) shows nothing.
      if (tree && this.personal.size > 0 && hasBinding(tree) && !hasBinding(withoutPersonal(tree, this.personal))) return { root: null };
      return { root: tree ? this.bindControls(tree) : null };
    } finally {
      this.page = prevPage;
      this.record = prevRecord;
    }
  }

  resolveTree(page: any, o: { record: boolean } = { record: true }): DocNode | null {
    return this.resolvePage(page, o).root;
  }

  /**
   * Controls bound to tables of the page (`bound_to_targets` in the block catalogue: filter bar, saved views) keep
   * only the targets actually sent as data-bound blocks; a control left without one is dropped, so a principal who
   * may not read a list gets no control over it (and a fallback notice is not a target).
   */
  private bindControls(tree: DocNode): DocNode {
    if (this.opts.unsafeMutation === 'skip_target_binding') return tree;
    const bound = new Set<string>();
    walkDoc(tree, (n) => {
      if (n.type === 'block' && (typeof n.props.query === 'string' || typeof n.props.source === 'string')) bound.add(n.id);
    });
    // k-list-refresh: a refresh action reads again only blocks sent to this principal that read a query (the walk
    // took every denied one out); one left with none is dropped (who may not read a list gets no way to read it again)
    const queries = this.b.files.tenant.queries ?? {};
    const reads = new Set<string>();
    walkDoc(tree, (n) => {
      if (n.type === 'block' && readsQuery(n.props, queries)) reads.add(n.id);
    });
    walkDoc(tree, (n) => {
      if (n.type !== 'block' || !n.actions?.some((a) => a.kind === 'refresh')) return;
      n.actions = n.actions.flatMap((a): DocAction[] => {
        if (a.kind !== 'refresh') return [a];
        const nodes = a.nodes.filter((t) => reads.has(t));
        return nodes.length ? [{ ...a, nodes }] : [];
      });
    });
    // a period may target an entry of the page's data: held while a block that is sent reads it
    const read = new Set<string>();
    walkDoc(tree, (n) => void (n.type === 'block' && typeof n.props.source === 'string' && read.add(n.props.source)));
    const keep = (n: DocNode): boolean => {
      if (n.type !== 'block' || !this.b.core.blocks[n.block]?.bound_to_targets) return true;
      const targets = (n.props.targets ?? []).filter((t: string) => bound.has(t) || (n.block === 'timeframe@1' && read.has(t)));
      if (!targets.length) return (this.prune(n.id, 'no_target'), false);
      n.props.targets = targets;
      return true;
    };
    const visit = (n: any) => {
      for (const k of ['children', 'primary', 'secondary']) if (Array.isArray(n[k])) n[k] = n[k].filter(keep).map((c: any) => (visit(c), c));
      if (n.type === 'tabs') for (const t of n.tabs) (t.children = t.children.filter(keep)).forEach(visit);
      if (n.type === 'repeat') visit(n.template);
    };
    if (!keep(tree)) return { type: 'stack', id: tree.id, gap: 4, children: [] } as DocNode;
    visit(tree);
    return tree;
  }

  private fb(f: ScreenDoc['fallbacks'][number]) {
    if (this.record) this.fallbacks.push(f);
  }

  /** Whether this principal may read an authored block: its props walk with no reference denied (a form's own
   *  `row.<field>` bindings resolve as in the main walk). */
  private readable(block: string, props: unknown): boolean {
    const schema = blockSchema(this.b, block);
    if (!schema) return true;
    const p = structuredClone(props ?? {});
    this.formProps = block.startsWith('form@') ? p : null;
    try {
      return this.walk(schema, p) !== DENY;
    } finally {
      this.formProps = null;
    }
  }

  private prune(node: string, reason: string): null {
    if (this.record) this.pruned.push({ node, reason });
    return null;
  }

  node(n: any): DocNode | null {
    const sc = this.sel.size;
    if (!this.staticIf(n.show_if, `node ${n.id}`)) return this.prune(n.id, 'show_if');
    const o = overridesAt(n.at, sc);
    if (o.hidden) return this.prune(n.id, `hidden@${sc}`);
    const span = o.span ?? cascade<number>(n.span, sc) ?? 12;
    const withSpan = (d: DocNode | null): DocNode | null => (d ? Object.assign(d, { span }) : null);
    const kids = (list: any[]) =>
      (list ?? [])
        .map((c, i) => ({ c, i, ord: overridesAt(c.at, sc).order ?? c.order ?? 0 }))
        .sort((a, b) => a.ord - b.ord || a.i - b.i)
        .map(({ c }) => this.node(c))
        .filter((x): x is DocNode => !!x);

    switch (n.type) {
      case 'stack':
      case 'grid': {
        const children = kids(n.children);
        if (!children.length) return this.prune(n.id, 'empty');
        // k-dashboard-personal: over the tiles this reader sees only, so a kept layout never names one they may not
        const personal = n.type === 'grid' && n.personal ? { personal: this.personalGrid(n.personal, children.map((c) => c.id)) } : {};
        return withSpan({ type: n.type, id: n.id, gap: n.gap ?? 4, ...personal, children } as DocNode);
      }
      case 'region': {
        const children = kids(n.children);
        if (!children.length) return this.prune(n.id, 'empty');
        const close = n.drawer ? this.action(n.drawer.close) : null;
        const drawer = n.drawer && close ? { drawer: { open_on: n.drawer.open_on, close, ...(n.drawer.presentation === 'inline' ? { presentation: 'inline' } : {}), ...(n.drawer.subtitle ? { subtitle: this.t(n.drawer.subtitle) } : {}) } } : {};
        // a drawer is already folded away until its route opens it: `collapsible` only applies on the page itself
        const fold = n.collapsible && !n.drawer ? { collapsible: { label: this.t(n.collapsible.label), collapsed: !!n.collapsible.collapsed } } : {};
        // G-PCL-10: a section title (the walk already dropped a count whose query this reader may not run)
        const title = n.title ? { title: n.title } : {};
        return withSpan({ type: 'region', id: n.id, label: this.t(n.label), ...(o.collapse === 'sheet' ? { collapse: 'sheet' } : {}), ...drawer, ...fold, ...title, children } as DocNode);
      }
      case 'split': {
        const primary = kids(n.primary);
        const secondary = kids(n.secondary);
        if (!primary.length && !secondary.length) return this.prune(n.id, 'empty');
        if (!primary.length || !secondary.length) return withSpan({ type: 'stack', id: n.id, gap: 4, children: [...primary, ...secondary] });
        const [a, b] = String(n.ratio ?? '1/1').split('/').map(Number);
        return withSpan({
          type: 'split',
          id: n.id,
          ratio: [a, b],
          ...(o.collapse === 'stack' || o.collapse === 'tabs' ? { collapse: o.collapse } : {}),
          labels: { primary: this.t(n.labels?.primary ?? { t: 'split.list' }), secondary: this.t(n.labels?.secondary ?? { t: 'split.detail' }) },
          primary,
          secondary,
        });
      }
      case 'tabs': {
        // the node's own variant (G-PCC-PW8), unless a size class's override names one
        const tabsVariant = o.variant ?? n.variant;
        const tabs = (n.tabs ?? [])
          .filter((t: any) => this.staticIf(t.show_if, `tab ${t.id}`) || (this.prune(t.id, 'show_if'), false))
          .map((t: any) => ({ id: t.id, label: this.t(t.label), children: kids(t.children) }))
          .filter((t: any) => t.children.length || (this.prune(t.id, 'empty'), false));
        if (!tabs.length) return this.prune(n.id, 'empty');
        // Filter presets over one table (G64): kept while their table is (the walk may have removed it); a renderer
        // without presets shows the one tab
        if (n.presets && tabs.length === 1) {
          let target = false;
          for (const c of tabs[0].children) walkDoc(c, (d) => void (d.type === 'block' && d.id === n.presets.target && (target = true)));
          if (target)
            return withSpan({
              type: 'tabs',
              id: n.id,
              ...(tabsVariant ? { variant: tabsVariant } : {}),
              tabs,
              presets: { target: n.presets.target, items: n.presets.items.map((p: any) => ({ id: p.id, label: this.t(p.label), ...(p.where ? { where: p.where } : {}) })) },
            });
        }
        if (tabs.length === 1) return withSpan({ type: 'stack', id: n.id, gap: 4, children: tabs[0].children });
        return withSpan({ type: 'tabs', id: n.id, ...(tabsVariant ? { variant: tabsVariant } : {}), tabs });
      }
      case 'repeat': {
        const src = this.page?.data?.[n.source];
        if (!src || !this.canQuery(src.query)) return this.prune(n.id, 'access');
        const outer = this.itemQuery;
        this.itemQuery = src.query;
        const template = this.node(n.template);
        this.itemQuery = outer;
        if (!template) return this.prune(n.id, 'empty');
        return withSpan({ type: 'repeat', id: n.id, source: n.source, max: n.max ?? 12, template });
      }
      case 'block':
        return withSpan(this.block(n, o));
      default:
        return this.prune(n.id ?? '?', 'unknown_type');
    }
  }

  block(n: any, o: Record<string, any>): DocNode | null {
    const recorded: ScreenDoc['fallbacks'] = [];
    const out = this.blockInner(n, o, recorded);
    if (out) for (const f of recorded) this.fb(f);
    return out;
  }

  private blockInner(n: any, o: Record<string, any>, recorded: ScreenDoc['fallbacks']): DocNode | null {
    const sc = this.sel.size;
    const fb = (f: ScreenDoc['fallbacks'][number]) => recorded.push(f);
    // 1. client capabilities first, on the authored props: downgrade, node fallback or the update notice.
    //    Access is checked first on the authored block (a client that lacks it gets nothing for a block it may not
    //    read), then on whatever is actually sent, fallbacks included.
    let block: string = n.block;
    // A block of a module that is off goes, with its fallback: the module is not there for this tenant.
    if (this.blockOff(block)) return this.prune(n.id, 'module_off');
    // The form's variant for this reader (`applies_when`, a presentation rule), before a downgrade merges its groups.
    let props: any = this.variant(block, structuredClone(n.props ?? {}));
    if (!props) return this.prune(n.id, 'presentation');
    let fallback_of: string | undefined;
    let notice = false;
    const caps = this.sel.client.blocks;
    const required: string[] = [block, ...(n.requires?.client ?? [])];
    if (!required.every((r) => caps.includes(r))) {
      // A block this principal may not read is pruned here, as it is on a client that has the block: no downgrade,
      // authored fallback or update notice stands in for something the reader could never see, and says it is there.
      if (!this.readable(n.block, n.props)) return this.prune(n.id, 'access');
      let cur = block;
      let p = props;
      while (!caps.includes(cur) && this.b.core.blocks[cur]?.downgrade) {
        p = DOWNGRADERS[cur]?.(p) ?? p;
        cur = this.b.core.blocks[cur].downgrade!;
      }
      const extraOk = (n.requires?.client ?? []).every((r: string) => caps.includes(r));
      if (caps.includes(cur) && extraOk) {
        fb({ node: n.id, from: block, to: cur, reason: { code: 'ui.block.downgraded', params: { from: block, to: cur } } });
        block = cur;
        props = p;
      } else if (n.fallback && caps.includes(n.fallback.block)) {
        fb({ node: n.id, from: block, to: n.fallback.block, reason: { code: 'ui.block.fallback', params: { block, fallback: n.fallback.block } } });
        fallback_of = block;
        block = n.fallback.block;
        props = this.variant(block, structuredClone(n.fallback.props ?? {}));
        if (!props) return this.prune(n.id, 'presentation');
      } else {
        if (this.b.core.blocks[block]?.silent) return this.prune(n.id, 'client');
        const missing = required.find((r) => !caps.includes(r))!;
        fb({ node: n.id, from: block, to: 'notice@1', reason: { code: 'ui.block.unsupported', params: { block: missing } } });
        fallback_of = block;
        block = 'notice@1';
        props = { label: { t: 'notice.update_app' }, tone: 'info', reason: { code: 'ui.block.unsupported', params: { block: missing } } };
        notice = true;
      }
    }
    if (this.blockOff(block)) return this.prune(n.id, 'module_off');
    // 2. deny by default: the block must have a props schema (core or declared plugin block) and match it
    const schema = blockSchema(this.b, block);
    if (!schema) return this.prune(n.id, 'unknown_block');
    if (!schema.safeParse(props).success) return this.prune(n.id, 'invalid_props');
    // 3. access: every typed ref anywhere in the props (and the block's actions) is checked
    if (this.opts.unsafeMutation === 'skip_prop_walk') {
      if (['query', 'command'].some((k) => typeof props[k] === 'string' && !this.refAllowed(k as RefKind, props[k])) || (props.source && !this.canSource(props.source))) return this.prune(n.id, 'access');
      props = this.walk(schema, props, { refs: false }); // labels only
    } else {
      this.formProps = block.startsWith('form@') ? props : null;
      const walked = this.walk(schema, props);
      this.formProps = null;
      if (walked === DENY) return this.prune(n.id, 'access');
      if (block.startsWith('form@') && this.lostRequiredField(props, walked)) return this.prune(n.id, 'access.required_field');
      props = walked;
      if (!schema.safeParse(props).success) return this.prune(n.id, 'access.incomplete');
    }
    if (props.row_action) {
      const a = this.action(props.row_action);
      if (a) props.row_action = a;
      else delete props.row_action;
    }
    if (props.row_actions) props.row_actions = props.row_actions.map((a: any) => this.action(a)).filter(Boolean);
    if (props.empty?.action) {
      const a = this.action(props.empty.action);
      if (a) props.empty.action = a;
      else delete props.empty.action;
    }
    if (props.route) {
      const a = this.action(props.route);
      if (a) props.route = a;
      else delete props.route;
    }
    // the node's actions were walked with the page (resolvePage): converted only
    const actions = notice ? [] : ((n.actions ?? []).map((a: any) => this.action(a)).filter(Boolean) as DocAction[]);

    // 4. form widgets that need a client widget
    if (block.startsWith('form@') && props.own_fields) props.own_fields.columns = cascade(props.own_fields.columns, sc) ?? 1;
    if (block.startsWith('form@') && Array.isArray(props.layout)) {
      for (const g of props.layout) {
        g.columns = cascade(g.columns, sc) ?? 1;
        g.fields = g.fields.map((f: any) => {
          if (typeof f === 'string') return f;
          const vf = this.showIf(f.show_if); // form fields: client-time rules are evaluated by the form
          if (vf === false) return null;
          const g2: any = { ...f };
          if (vf !== 'client') delete g2.show_if;
          if (f.requires?.client?.some((w: string) => !this.sel.client.widgets.includes(w))) {
            fb({ node: `${n.id}.${f.field}`, from: f.widget, to: f.fallback?.widget ?? 'default', reason: { code: 'ui.widget.fallback', params: { widget: f.widget } } });
            g2.widget = f.fallback?.widget;
            if (f.fallback?.label) g2.label = f.fallback.label;
          }
          delete g2.requires;
          delete g2.fallback;
          return g2;
        }).filter(Boolean);
      }
      props.fields_meta = this.b.core.entities[props.entity] ?? {};
      const self = selfUpdateOf(this.b.core.records?.[props.entity], props);
      if (self) props.self_update = self;
      const answers = selfAnswersOf(this.b.core.records?.[props.entity], props);
      if (answers) props.self_answers = answers;
    }
    // a contact proof is given the column of its proof (validated: one of the entity's `unique_contacts`)
    if (block === 'contact-proof@1') props.proven = this.b.core.records?.[this.b.files.tenant.queries?.[props.query]?.entity]?.contacts?.[props.field];
    // 5. per-size-class values inside props
    if (Array.isArray(props.columns)) {
      props.columns = props.columns.filter((c: any) => typeof c === 'string' || !overridesAt(c.at, sc).hidden).map((c: any) => (typeof c === 'string' ? c : (({ at, ...rest }) => rest)(c)));
    }
    if (props.views) props.views = cascade(props.views, sc);
    if (o.density) props.density = o.density;
    if (o.collapse === 'cards') props.collapse = 'cards';

    const out: DocNode = {
      type: 'block',
      id: n.id,
      block,
      props, // labels localised by the walk
      actions,
      ...(o.variant ? { variant: o.variant } : {}),
      ...(fallback_of ? { fallback_of } : {}),
    };
    return out;
  }

  nav(): ScreenDoc['nav'] {
    // the navigation walked once: items whose route or required query this principal may not use are gone, labels
    // and quick actions are resolved, whatever keys they sit under
    const walked = this.walk(Navigation, this.b.files.navigation);
    const nav: any = walked === DENY ? { items: [], groups: [], quick_actions: [] } : walked;
    // the inbox bell as walked: gone when this principal may not read its query or open its route
    const bell = nav.bell;
    const pattern = (cascade<string>(this.b.files.navigation.pattern, this.sel.size) ?? 'bottom-tabs') as ScreenDoc['nav']['pattern'];
    const items: DocNavItem[] = [];
    for (const it of nav.items ?? []) {
      if (!this.staticIf(it.show_if, `nav ${it.id}`)) continue;
      items.push({ id: it.id, label: it.label, icon: it.icon, ...(it.route ? { route: it.route } : {}), ...(it.args ? { args: it.args } : {}), ...(it.href ? { href: it.href } : {}), ...(it.group ? { group: it.group } : {}), ...(it.place === 'footer' ? { place: 'footer' as const } : {}), ...(it.kind === 'help' && SEARCH_PLATFORMS.has(this.sel.client.platform) ? { help: true as const } : {}), ...(it.badge ? { badge: { query: it.badge.query, count: it.badge.count ?? 'total' } } : {}), ...(it.contexts ? { contexts: it.contexts } : {}) });
    }
    let shown = items;
    let more: DocNavItem[] = [];
    if (pattern === 'bottom-tabs') {
      // footer items (help, settings) are never a tab: they go under "more", after the tabs that do not fit
      const tabs = items.filter((i) => i.place !== 'footer');
      const foot = items.filter((i) => i.place === 'footer');
      if (tabs.length > 5 || foot.length > 0) {
        const fit = tabs.length > 5 ? 4 : tabs.length;
        shown = tabs.slice(0, fit);
        more = [...tabs.slice(fit), ...foot];
      }
    }
    return {
      pattern,
      // G-PCL-2: icon-only bottom tabs (the labels stay their accessible names); other patterns keep their labels
      ...(pattern === 'bottom-tabs' && nav.tabs?.labels === false ? { tab_labels: false as const } : {}),
      items: shown,
      more,
      // a group none of whose items this principal sees is not sent
      groups: (nav.groups ?? []).filter((g: any) => items.some((i) => i.group === g.id)).map((g: any) => ({ id: g.id, label: g.label, ...(g.icon ? { icon: g.icon } : {}), ...(g.collapsed ? { collapsed: true } : {}) })),
      quick_actions: (nav.quick_actions ?? []).map((a: any) => this.action(a)).filter(Boolean) as DocAction[],
      // the search, when declared and the client draws it (the web shell; a native client keeps no search, its plain
      // fallback): its sources are walked above (one this principal may not read or open is gone)
      ...(nav.search && SEARCH_PLATFORMS.has(this.sel.client.platform)
        ? { search: { sources: (nav.search.sources ?? []).map((s: any) => ({ id: s.id, label: s.label, query: s.query, label_field: s.label_field, ...(s.details ? { details: s.details } : {}), route: s.route, arg: s.arg ?? 'id' })) } }
        : {}),
      // the light/dark switch, when declared and the client draws it (the web shell, like the search)
      ...(nav.scheme_switch === true && SEARCH_PLATFORMS.has(this.sel.client.platform) ? { scheme_switch: true as const } : {}),
      ...(nav.popups === true ? { popups: true as const } : {}),
      // G105: sign out, when declared (every client: a person signs out on a phone as on the web)
      ...(nav.sign_out ? { sign_out: nav.sign_out.end_session ? { end_session: nav.sign_out.end_session } : {} } : {}),
      // the header's mode switch: its options are walked above (one whose route this principal may not open is gone);
      // sent only with two or more left and to a client that draws mode-switch@1
      ...(nav.mode_switch && (nav.mode_switch.options ?? []).length >= 2 && this.sel.client.blocks.includes('mode-switch@1')
        ? { mode_switch: { label: nav.mode_switch.label, options: nav.mode_switch.options.map((o: any) => ({ label: o.label, route: o.route, ...(o.args ? { args: o.args } : {}), ...(o.icon ? { icon: o.icon } : {}), ...(o.id ? { id: o.id } : {}) })) } }
        : {}),
      // G-PCC-PW10: the user menu, when declared, to the web shell: its items and its name as walked above
      ...(nav.user_menu && SEARCH_PLATFORMS.has(this.sel.client.platform)
        ? {
            user_menu: {
              ...(nav.user_menu.name_from ? { name_from: { query: nav.user_menu.name_from.query, field: nav.user_menu.name_from.field } } : {}),
              // G-PCC #380: the reader's roles in plain words, in the order the menu declares them
              ...(this.roleText(nav.user_menu.roles?.labels) ? { role: this.roleText(nav.user_menu.roles?.labels) } : {}),
              items: (nav.user_menu.items ?? []).map((i: any) => ({ label: i.label, route: i.route, ...(i.args ? { args: i.args } : {}), ...(i.icon ? { icon: i.icon } : {}) })),
            },
          }
        : {}),
      // the inbox bell: walked above (a principal that may not read its query or open its route has none); sent to a
      // client that draws inbox@1, which reads the inbox read model the bell counts from
      ...(bell && this.sel.client.blocks.includes('inbox@1')
        ? { bell: { query: bell.query, route: bell.route, ...(bell.args ? { args: bell.args } : {}), ...(bell.label !== undefined ? { label: bell.label } : {}) } }
        : {}),
    };
  }
}

/** The client platforms whose shell draws the search dialog (Mod+K). */
const SEARCH_PLATFORMS = new Set(['web']);

/** Block down-converters (CHAOS pattern): props of version N → N-1. */
export const DOWNGRADERS: Record<string, (p: any) => any> = {
  'table@2': (p) => {
    const { collapse, collapse_at, card, row_detail, drag_source, density, variant, ...rest } = p;
    return { ...rest, row_actions: (p.row_actions ?? []).map((a: any) => ({ ...a, presentation: 'button' })) };
  },
  'form@2': (p) => ({
    ...p,
    // one group, one column; field rules (show_if) are kept: form@1 evaluates them too
    // `required_if` (a form@2 display hint) is dropped: the server refuses the write all the same
    layout: [{ fields: p.layout.flatMap((g: any) => g.fields).map((f: any) => (typeof f === 'object' && f.required_if ? (({ required_if, ...rest }) => rest)(f) : f)) }],
    autosave: 'off',
  }),
};

/** Runtime strings a renderer may need (fixed key families, resolved for the locale). */
/** Every id a node tree names under `key`, wherever it sits (block props, create buttons, drag sources, actions): any
 * string under that key counts, so whatever survived the prop walk under a ref key is what gets labels and routes.
 * Free-key maps (`args`, `params`, `values`...: the `map` role, held to these keys by the schema fitness test) are
 * skipped: an entry named `call` or `command` there is a name or a binding, never a reference the walk decided. */
function namedOf(v: unknown, key: string, out = new Set<string>()): Set<string> {
  if (Array.isArray(v)) v.forEach((x) => namedOf(x, key, out));
  else if (v && typeof v === 'object')
    for (const [k, x] of Object.entries(v)) {
      if (FREE.has(k)) continue;
      typeof x === 'string' && k === key ? out.add(x) : namedOf(x, key, out);
    }
  return out;
}

/** The key families the renderers ask for by key (`ctx.s`); each ships whole to every document, in its locale,
 * plus the two loading and error texts of the `state` family (its other keys are packs' state labels). */
export const RUNTIME_FAMILIES = /^(runtime|dashboard|toast|reason|notice|form|table|calendar|region|field|option|filter|view|history|onboarding|settings|action|directory|picker|quiz|board|shell|inbox|message|bulk|chart|compare|contact|chooser|file|import|media|order|video|weekly|tile|timeframe)\.|^state\.(loading|error|retry)$/;

/** Strings the renderer asks for by key at run time: fixed families, plus the labels of each command and each module
 * route (`call.<id>`, `call.<id>.<input>...`) the pruned document still names (never one a role may not use). The
 * `reason` family ships whole: refusal messages say what went wrong, never which commands or routes exist. */
function runtimeStrings(all: Record<string, string>, root: DocNode): Record<string, string> {
  const commands = namedOf(root, 'command');
  const calls = namedOf(root, 'call');
  // the words of the settings' choices: only a page that shows the settings carries them
  const settings = namedOf(root, 'block').has('settings@1');
  const callOf = (k: string) => [...calls].some((c) => k === `call.${c}` || k.startsWith(`call.${c}.`));
  return Object.fromEntries(
    Object.entries(all).filter(
      ([k]) =>
        RUNTIME_FAMILIES.test(k) ||
        (settings && k.startsWith('word.')) ||
        (k.startsWith('command.') && commands.has(k.slice('command.'.length))) ||
        (k.startsWith('call.') && callOf(k)),
    ),
  );
}

/** G-PCW-58: a built document without the texts every document of its tenant and locale carries alike. The fixed runtime
 *  families (RUNTIME_FAMILIES, the same for every role, page, size class and client) move to `texts`, written once as
 *  `texts/<tenant>/<locale>-<hash>.json`; the document keeps the rest (the labels of the commands and module routes it still
 *  names, pruned by role) and names the file in `texts`. The renderer joins them back, the document's own over the file. */
export function splitTexts(doc: ScreenDoc): { doc: ScreenDoc; texts: Record<string, string> } {
  const texts: Record<string, string> = {};
  const own: Record<string, string> = {};
  for (const [k, v] of Object.entries(doc.strings)) (RUNTIME_FAMILIES.test(k) ? texts : own)[k] = v;
  // the file's name carries its content's hash: a new build's documents name a new file, so an open app never joins
  // them to the texts of an earlier build (a kept or cached copy)
  return { doc: { ...doc, strings: own, texts: `${doc.key.locale}-${textsHash(texts)}` }, texts };
}

/** FNV-1a (32 bits, hex) of the texts as written: names the file, not a security measure. */
function textsHash(texts: Record<string, string>): string {
  let h = 0x811c9dc5;
  for (const c of JSON.stringify(texts)) {
    h ^= c.charCodeAt(0);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, '0');
}

/** How to post to each module route the pruned document still names, and its input. */
function callsOf(b: Bundle, root: DocNode): Record<string, DocCall> {
  return Object.fromEntries([...namedOf(root, 'call')].flatMap((id) => {
    const d = b.core.calls?.[id];
    return d ? [[id, { method: d.method, path: d.path, input: d.input, at: d.at, preview: d.preview, ...(d.affects ? { affects: d.affects } : {}), ...(d.conflicts ? { conflicts: d.conflicts } : {}), ...(d.checks ? { checks: d.checks } : {}) }]] : [];
  }));
}

export function compileScreen(b: Bundle, sel: Selection, opts: CompileOptions = {}): { doc: ScreenDoc | UpdateRequiredDoc; compiler: Compiler | null } {
  const min = b.files.tenant.clients.min_version[sel.client.platform];
  if (min && semverLt(sel.client.app_version, min)) {
    const reason: ReasonCode = { code: 'client.version_below_min', params: { min, current: sel.client.app_version, platform: sel.client.platform } };
    const text = interpolate(b.strings[sel.locale]?.['reason.client.version_below_min'] ?? reason.code, reason.params);
    return { doc: { format: 'screen/1', kind: 'update_required', tenant: b.files.tenant.tenant, reason, text }, compiler: null };
  }
  const c = new Compiler(b, sel, opts);
  const pageId = c.resolveRoute(sel.route);
  const page = b.pages[pageId];
  if (!page) throw new Error(`unknown page ${pageId}`);
  const resolved = c.resolvePage(page);
  const root = resolved.root ?? ({ type: 'stack', id: 'root', gap: 4, children: [] } as DocNode);
  // keep only page data entries still used by surviving nodes, and only those Cedar allows
  const used = new Set<string>();
  walkDoc(root, (n) => {
    if (n.type === 'block' && n.props.source) used.add(n.props.source);
    if (n.type === 'repeat') used.add(n.source);
    // a binding that reads the page's record (`<data>.<field>`: a table's filter_from, a form's values) needs its entry
    if (n.type === 'block') for (const v of [...Object.values(n.props.filter_from ?? {}), ...Object.values(n.props.values ?? {}), ...Object.values(n.props.start_values ?? {})]) used.add(String(v).split('.')[0]);
    // ... and so does a quiz's own share
    if (n.type === 'block') for (const v of [n.props.pass_from, n.props.trophy_from]) if (v) used.add(v.split('.')[0]);
  });
  const data = Object.fromEntries(Object.entries(page.data ?? {}).filter(([k, v]: any) => used.has(k) && c.canQuery(v.query))) as ScreenDoc['data'];
  const strings = b.strings[sel.locale] ?? {};
  const doc: ScreenDoc = {
    format: 'screen/1',
    kind: 'screen',
    tenant: b.files.tenant.tenant,
    page: pageId,
    route: sel.route,
    title: c.t(page.title),
    key: {
      bundle: b.hash,
      roles: [...sel.roles].sort(),
      size_class: sel.size,
      client: sel.client.id,
      caps: createHash('sha256').update([...sel.client.blocks, ...sel.client.widgets].sort().join(',')).digest('hex').slice(0, 8),
      locale: sel.locale,
    },
    theme: { scheme: b.files.theme.defaults.scheme, density: b.files.theme.defaults.density, ref: `${b.files.theme.defaults.scheme === 'auto' ? 'light' : b.files.theme.defaults.scheme}-${b.files.theme.defaults.density}`, ...themeSizes(b) },
    nav: c.nav(),
    data,
    root,
    fallbacks: c.fallbacks,
    strings: runtimeStrings(strings, root),
    calls: callsOf(b, root),
  };
  return { doc, compiler: c };
}

export function walkDoc(n: DocNode, fn: (n: DocNode) => void) {
  fn(n);
  if ('children' in n) n.children.forEach((c) => walkDoc(c, fn));
  if (n.type === 'split') [...n.primary, ...n.secondary].forEach((c) => walkDoc(c, fn));
  if (n.type === 'tabs') n.tabs.forEach((t) => t.children.forEach((c) => walkDoc(c, fn)));
  if (n.type === 'repeat') walkDoc(n.template, fn);
}

export function docSize(doc: unknown): { bytes: number; gz: number } {
  const s = JSON.stringify(doc);
  return { bytes: Buffer.byteLength(s), gz: gzipSync(s).length };
}

export function countBlocks(n: DocNode | any): number {
  let c = 0;
  walkDoc(n, (x) => {
    if (x.type === 'block') c++;
  });
  return c;
}

/** The size classes the theme sets values for, as the screen doc lists them (empty: the base theme file at every size). */
function themeSizes(b: { core: { resolver: unknown }; files: { theme: unknown; packTheme?: unknown } }): { sizes?: SizeClass[] } {
  const { overlay, pack } = layersOf(b.core.resolver, b.files.theme, b.files.packTheme);
  const sizes = sizesOf(overlay, pack) as SizeClass[];
  return sizes.length ? { sizes } : {};
}

/** An action's icon-only look: its icon and tone names, as declared (the schema checked them against the registries). */
function look(a: { icon?: string; tone?: string }): { icon?: string; tone?: string } {
  return { ...(a.icon ? { icon: a.icon } : {}), ...(a.tone ? { tone: a.tone } : {}) };
}

/**
 * G89 self edit: an edit form of its entity's own update whose every field (laid out, and fixed by `values`) is one
 * the record's own person may change themself (`access.self_update`) gets that list, so the runtime enables it on the
 * row's `_can.self_update` and sends only those fields. Any other form: undefined (it needs `edit`, as before).
 */
export function selfUpdateOf(rc: { self_update?: string[] } | undefined, props: any): string[] | undefined {
  const own = rc?.self_update ?? [];
  if (!own.length || props.mode !== 'edit' || props.command !== `${props.entity}.update`) return undefined;
  const fields = formFields(props);
  return fields.length && fields.every((f: string) => own.includes(f)) ? [...own] : undefined;
}

/** The fields a form writes: laid out, and fixed by `values`. */
const formFields = (props: any): string[] => [...(props.layout ?? []).flatMap((g: any) => (g.fields ?? []).map((f: any) => (typeof f === 'string' ? f : f.field))), ...Object.keys(props.values ?? {})];

/**
 * A self edit that asks some of the person's answers, theirs for a while only (`access.self_update.until`): which of
 * its fields are always theirs (`own`) and which are answers. The runtime opens each kind by its own flag of the row,
 * `_can.self_update` and `_can.self_answers`. It is a mark of its own, never `self_update`: an app that does not know
 * it would open the form by the one flag and leave the answers out of the write.
 */
export function selfAnswersOf(rc: { self_update?: string[]; self_answers?: string[] } | undefined, props: any): { own: string[]; answers: string[] } | undefined {
  const until = rc?.self_answers ?? [];
  if (props.mode !== 'edit' || props.command !== `${props.entity}.update`) return undefined;
  const fields = formFields(props);
  const answers = fields.filter((f) => until.includes(f));
  const own = fields.filter((f) => rc?.self_update?.includes(f));
  return answers.length && answers.length + own.length === fields.length ? { own, answers } : undefined;
}
