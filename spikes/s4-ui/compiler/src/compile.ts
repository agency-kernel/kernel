// Tenant config → screen document per (role set, size class, client capabilities, locale).
// Spike in TypeScript; production compiles in the Rust kernel with the same rules.
import { createHash } from 'node:crypto';
import { gzipSync } from 'node:zlib';
import type { ClientManifest, DocAction, DocCall, DocNavItem, DocNode, ReasonCode, ScreenDoc, SizeClass, UpdateRequiredDoc } from '@s4/schema';
import { Action, BLOCK_PROPS, pluginBlockSchema, REF_FREE_KEYS, REF_KINDS, type RefKind, HOME_ROUTE } from '@s4/schema';
import type { z } from 'zod';
import { cascade, celBool, celRoots, COMPILE_TIME_ROOTS, decide, interpolate, principalFor, type Principal } from '@s4/runtime';
import { expandPage } from './overlay.ts';
import type { Core, TenantFiles } from './load.ts';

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
  const strings: Record<string, Record<string, string>> = {};
  for (const l of files.tenant.locales) strings[l] = { ...(core.i18n[l] ?? {}), ...(files.i18n[l] ?? {}) };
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
};

const REF_KEYS = new Set<string>(REF_KINDS);
const FREE = new Set<string>(REF_FREE_KEYS);
const DENY = Symbol('deny');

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

/** Does a compiled subtree hold anything access-controlled (a binding or an action the principal kept)? */
function hasBinding(v: any): boolean {
  if (Array.isArray(v)) return v.some(hasBinding);
  if (v && typeof v === 'object') return Object.entries(v).some(([k, x]) => (typeof x === 'string' ? REF_KEYS.has(k) && k !== 'route' : !FREE.has(k) && hasBinding(x)));
  return false;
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

export class Compiler {
  private routeMemo = new Map<string, boolean>();
  private inProgress = new Set<string>();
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
  /** Localise every `{t: key}` inside props. */
  localise(v: any): any {
    if (isLabel(v)) return this.t(v);
    if (Array.isArray(v)) return v.map((x) => this.localise(x));
    if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, this.localise(x)]));
    return v;
  }
  celCtx() {
    const c = this.sel.client;
    return { principal: this.principal, client: { id: c.id, platform: c.platform, form: this.sel.size === 'compact' ? 'phone' : this.sel.size === 'medium' || this.sel.size === 'expanded' ? 'tablet' : 'desktop' } };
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
    }
  }
  /**
   * Deny-by-default prop walk: every string under a ref key (command, query, source, route, plugin),
   * at any depth, must be allowed. A denied ref removes the object holding it (an action, a drag slot, an
   * `on_success`); a denied ref directly on the props denies the whole block (DENY).
   */
  walkRefs(v: any): any {
    if (Array.isArray(v)) return v.map((x) => this.walkRefs(x)).filter((x) => x !== DENY);
    if (v && typeof v === 'object') {
      for (const [k, x] of Object.entries(v)) if (typeof x === 'string' && REF_KEYS.has(k) && !this.refAllowed(k as RefKind, x)) return DENY;
      const out: Record<string, unknown> = {};
      for (const [k, x] of Object.entries(v)) {
        const y = typeof x === 'string' || FREE.has(k) ? x : this.walkRefs(x);
        if (y !== DENY) out[k] = y;
      }
      return out;
    }
    return v;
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
    if (this.landed !== undefined) return this.landed;
    this.landed = Object.keys(this.b.pages)[0] ?? HOME_ROUTE; // while deciding: no loop through a nav link home
    const home = this.b.files.screens.home;
    const declared = home && home !== HOME_ROUTE ? this.resolveRoute(home) : null;
    const known = (page: string | null): page is string => !!page && page in this.b.pages;
    const navRoutes = (this.b.files.navigation?.items ?? []).map((i: any) => i.route).filter((x: unknown): x is string => typeof x === 'string' && x !== HOME_ROUTE);
    const firstReadable = [home, ...navRoutes].find((rt) => rt && rt !== HOME_ROUTE && known(this.resolveRoute(rt)) && this.routeOk(rt));
    this.landed = firstReadable ? this.resolveRoute(firstReadable) : known(declared) ? declared : this.landed;
    return this.landed;
  }
  private landed: string | undefined;

  /**
   * A route is reachable when its page still shows this principal something access-controlled: a block
   * bound to data it may read or a command it may run. Static content alone (a filter form, a notice)
   * does not make a page worth linking.
   */
  routeOk(route: string): boolean {
    if (this.allowAll) return true;
    const page = this.resolveRoute(route);
    if (this.routeMemo.has(page)) return this.routeMemo.get(page)!;
    if (this.inProgress.has(page)) return true;
    this.inProgress.add(page);
    const p = this.b.pages[page];
    const tree = p ? this.resolveTree(p, { record: false }) : null;
    const ok = !!tree && hasBinding(tree);
    this.inProgress.delete(page);
    this.routeMemo.set(page, ok);
    return ok;
  }

  action(a: any): DocAction | null {
    if (!Action.safeParse(a).success) return null; // deny by default: only the closed action union
    const vis = this.showIf(a.show_if);
    if (vis === false) return null;
    const client_if = vis === 'client' ? { show_if: a.show_if } : {};
    if (a.command) {
      if (!this.canCommand(a.command)) return null;
      if (a.input && !this.canQuery(a.input.query)) return null;
      if (a.form && !this.routeOk(a.form.route)) return null; // a form the principal cannot open: no button
      return {
        kind: 'command',
        command: a.command,
        ...(a.args ? { args: a.args } : {}),
        label: a.label ? this.t(a.label) : (this.strings[`command.${a.command}`] ?? a.command),
        ...(a.confirm ? { confirm: { text: this.t({ t: a.confirm.t }), ...(a.confirm.danger ? { danger: true } : {}) } } : {}),
        ...(a.presentation ? { presentation: a.presentation } : {}),
        ...(a.on_success && (typeof a.on_success === 'string' || this.routeOk(a.on_success.route)) ? { on_success: a.on_success } : {}),
        ...(a.form ? { form: a.form } : {}),
        ...(a.input ? { input: { ...a.input, ...(a.input.prompt ? { prompt: this.t(a.input.prompt) } : {}) } } : {}),
        ...client_if,
      };
    }
    if (a.call) {
      // the form is a route like any other; the call it posts to stays named on the action (pruning, labels)
      if (!this.canCall(a.call) || !this.routeOk(a.form.route)) return null;
      return { kind: 'route', route: a.form.route, ...(a.form.args ? { args: a.form.args } : {}), label: a.label ? this.t(a.label) : (this.strings[`call.${a.call}`] ?? a.call), call: a.call, ...client_if };
    }
    if (a.route) {
      if (!this.routeOk(a.route)) return null;
      return { kind: 'route', route: a.route, ...(a.args ? { args: a.args } : {}), ...(a.label ? { label: this.t(a.label) } : {}), ...client_if };
    }
    if (a.link) return { kind: 'link', href: a.link, label: this.t(a.label) };
    if (a.plugin) {
      if (!this.canPlugin(a.plugin)) return null;
      return { kind: 'plugin', plugin: a.plugin, ...(a.args ? { args: a.args } : {}), label: this.t(a.label) };
    }
    return null;
  }

  private page: any;
  private record = true;

  resolveTree(page: any, o: { record: boolean } = { record: true }): DocNode | null {
    const prevPage = this.page;
    const prevRecord = this.record;
    this.page = page;
    this.record = o.record;
    try {
      const tree = page.layout ? this.node(page.layout) : null;
      return tree ? this.bindControls(tree) : null;
    } finally {
      this.page = prevPage;
      this.record = prevRecord;
    }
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
    const keep = (n: DocNode): boolean => {
      if (n.type !== 'block' || !this.b.core.blocks[n.block]?.bound_to_targets) return true;
      const targets = (n.props.targets ?? []).filter((t: string) => bound.has(t));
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
        return withSpan({ type: n.type, id: n.id, gap: n.gap ?? 4, children } as DocNode);
      }
      case 'region': {
        const children = kids(n.children);
        if (!children.length) return this.prune(n.id, 'empty');
        const close = n.drawer ? this.action(n.drawer.close) : null;
        const drawer = n.drawer && close ? { drawer: { open_on: n.drawer.open_on, close } } : {};
        return withSpan({ type: 'region', id: n.id, label: this.t(n.label), ...(o.collapse === 'sheet' ? { collapse: 'sheet' } : {}), ...drawer, children } as DocNode);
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
        const tabs = (n.tabs ?? [])
          .filter((t: any) => this.staticIf(t.show_if, `tab ${t.id}`) || (this.prune(t.id, 'show_if'), false))
          .map((t: any) => ({ id: t.id, label: this.t(t.label), children: kids(t.children) }))
          .filter((t: any) => t.children.length || (this.prune(t.id, 'empty'), false));
        if (!tabs.length) return this.prune(n.id, 'empty');
        if (tabs.length === 1) return withSpan({ type: 'stack', id: n.id, gap: 4, children: tabs[0].children });
        return withSpan({ type: 'tabs', id: n.id, ...(o.variant ? { variant: o.variant } : {}), tabs });
      }
      case 'repeat': {
        const src = this.page?.data?.[n.source];
        if (!src || !this.canQuery(src.query)) return this.prune(n.id, 'access');
        const template = this.node(n.template);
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
    //    Access is checked afterwards on whatever is actually sent, fallbacks included.
    let block: string = n.block;
    // A block of a module that is off goes, with its fallback: the module is not there for this tenant.
    if (this.blockOff(block)) return this.prune(n.id, 'module_off');
    let props: any = structuredClone(n.props ?? {});
    let fallback_of: string | undefined;
    let notice = false;
    const caps = this.sel.client.blocks;
    const required: string[] = [block, ...(n.requires?.client ?? [])];
    if (!required.every((r) => caps.includes(r))) {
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
        props = structuredClone(n.fallback.props ?? {});
      } else {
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
    } else {
      const walked = this.walkRefs(props);
      if (walked === DENY) return this.prune(n.id, 'access');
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
    const actions = notice ? [] : ((n.actions ?? []).map((a: any) => this.action(a)).filter(Boolean) as DocAction[]);

    // 4. form widgets that need a client widget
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
    }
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
      props: this.localise(props),
      actions,
      ...(o.variant ? { variant: o.variant } : {}),
      ...(fallback_of ? { fallback_of } : {}),
    };
    return out;
  }

  nav(): ScreenDoc['nav'] {
    const nav = this.b.files.navigation;
    const pattern = (cascade<string>(nav.pattern, this.sel.size) ?? 'bottom-tabs') as ScreenDoc['nav']['pattern'];
    const items: DocNavItem[] = [];
    for (const it of nav.items) {
      if (!this.staticIf(it.show_if, `nav ${it.id}`)) continue;
      if (it.requires_query && !this.canQuery(it.requires_query)) continue;
      if (it.route && !this.routeOk(it.route)) continue;
      items.push({ id: it.id, label: this.t(it.label), icon: it.icon, ...(it.route ? { route: it.route } : {}), ...(it.args ? { args: it.args } : {}), ...(it.href ? { href: it.href } : {}), ...(it.group ? { group: it.group } : {}) });
    }
    let shown = items;
    let more: DocNavItem[] = [];
    if (pattern === 'bottom-tabs' && items.length > 5) {
      shown = items.slice(0, 4);
      more = items.slice(4);
    }
    return {
      pattern,
      items: shown,
      more,
      groups: (nav.groups ?? []).map((g: any) => ({ id: g.id, label: this.t(g.label), ...(g.collapsed ? { collapsed: true } : {}) })),
      quick_actions: (nav.quick_actions ?? []).map((a: any) => this.action(a)).filter(Boolean) as DocAction[],
    };
  }
}

/** Block down-converters (CHAOS pattern): props of version N → N-1. */
export const DOWNGRADERS: Record<string, (p: any) => any> = {
  'table@2': (p) => {
    const { collapse, card, drag_source, density, variant, ...rest } = p;
    return { ...rest, row_actions: (p.row_actions ?? []).map((a: any) => ({ ...a, presentation: 'button' })) };
  },
  'form@2': (p) => ({
    ...p,
    // one group, one column; field rules (show_if) are kept: form@1 evaluates them too
    layout: [{ fields: p.layout.flatMap((g: any) => g.fields) }],
    autosave: 'off',
  }),
};

/** Runtime strings a renderer may need (fixed key families, resolved for the locale). */
/** Every id a node tree names under `key`, wherever it sits (block props, create buttons, drag sources, actions): any
 * string under that key counts, so whatever survived the prop walk under a ref key is what gets labels and routes. */
function namedOf(v: unknown, key: string, out = new Set<string>()): Set<string> {
  if (Array.isArray(v)) v.forEach((x) => namedOf(x, key, out));
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) typeof x === 'string' && k === key ? out.add(x) : namedOf(x, key, out);
  return out;
}

/** Strings the renderer asks for by key at run time: fixed families, plus the labels of each command and each module
 * route (`call.<id>`, `call.<id>.<input>...`) the pruned document still names (never one a role may not use). The
 * `reason` family ships whole: refusal messages say what went wrong, never which commands or routes exist. */
function runtimeStrings(all: Record<string, string>, root: DocNode): Record<string, string> {
  const commands = namedOf(root, 'command');
  const calls = namedOf(root, 'call');
  const callOf = (k: string) => [...calls].some((c) => k === `call.${c}` || k.startsWith(`call.${c}.`));
  return Object.fromEntries(
    Object.entries(all).filter(
      ([k]) =>
        /^(runtime|toast|reason|notice|form|table|calendar|region|field|option|filter|view|history|settings|action|directory|picker)\./.test(k) ||
        (k.startsWith('command.') && commands.has(k.slice('command.'.length))) ||
        (k.startsWith('call.') && callOf(k)),
    ),
  );
}

/** How to post to each module route the pruned document still names, and its input. */
function callsOf(b: Bundle, root: DocNode): Record<string, DocCall> {
  return Object.fromEntries([...namedOf(root, 'call')].flatMap((id) => {
    const d = b.core.calls?.[id];
    return d ? [[id, { method: d.method, path: d.path, input: d.input, at: d.at, preview: d.preview, ...(d.affects ? { affects: d.affects } : {}), ...(d.conflicts ? { conflicts: d.conflicts } : {}) }]] : [];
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
  const root = c.resolveTree(page) ?? ({ type: 'stack', id: 'root', gap: 4, children: [] } as DocNode);
  // keep only page data entries still used by surviving nodes, and only those Cedar allows
  const used = new Set<string>();
  walkDoc(root, (n) => {
    if (n.type === 'block' && n.props.source) used.add(n.props.source);
    if (n.type === 'repeat') used.add(n.source);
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
    theme: { scheme: b.files.theme.defaults.scheme, density: b.files.theme.defaults.density, ref: `${b.files.theme.defaults.scheme === 'auto' ? 'light' : b.files.theme.defaults.scheme}-${b.files.theme.defaults.density}` },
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
