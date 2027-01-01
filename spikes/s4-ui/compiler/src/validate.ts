// Validation at save and publish (docs/ui-config.md §4.2). Every finding is a reason code with typed
// parameters (ADR 024); nothing here returns free text for clients to parse.
import type { z } from 'zod';
import { HOME_ROUTE, ONE_LOAD_BLOCKS, PERSONAL_TILES_MAX } from '@s4/schema';
import { CONTEXT_KEYS, CONTEXT_ROOT } from '@s4/schema';
import { Action, BOOKING_FIELDS, hostKey, FILTER_PANEL_OP, HISTORY_FIELDS, ONBOARDING_FIELDS, INT_WIDGETS, REF_FREE_KEYS, Navigation, Page, Search, Bell, UserMenu, pluginBlockSchema, Screens, SCOPE_ROOTS, SIZE_CLASSES, PackTheme, Tenant, ThemeOverlay, unwrap, walkValue, type ReasonCode, REPEAT_ITEM } from '@s4/schema';
import { cascade, celCheck, celRoots, COMPILE_TIME_ROOTS, DIRECTORY_FIELDS, DIRECTORY_LINK_FIELDS, directoryArg, fieldOf, tableFilterControl } from '@s4/runtime';
import { blockSchema, compileScreen, Compiler, countBlocks, docSize, type Bundle } from './compile.ts';
import { type Reachable } from './reachable.ts';
import { walk } from './overlay.ts';
import { repeatProblems } from './form-repeat.ts';
import { targetProblems } from './form-targets.ts';
import { validateTheme } from './tokens.ts';
import { readsQuery } from './reads.ts';

/** The types of a call's input a bulk bar asks (G-PCW-66): it draws and sends these as the call takes them. */
const BULK_CALL_ASKS: readonly string[] = ['text', 'date', 'choice', 'bool'];

const NAV_SHAPE = unwrap(Navigation).t._zod.def.shape;
const NAV_ITEM = unwrap(NAV_SHAPE.items).t._zod.def.element as z.ZodTypeAny;
const NAV_GROUP = unwrap(NAV_SHAPE.groups).t._zod.def.element as z.ZodTypeAny;

export const LIMITS = { depth: 8, blocks: 40, queries: 6, lazy_queries: 6, figures: 12, tabs: 12, nav_bottom_items: 7, nav_side_items: 12, nav_group_items: 12, doc_gz_bytes: 32 * 1024 } as const;

function zodIssues(file: string, schema: z.ZodTypeAny, value: unknown, out: ReasonCode[]) {
  const r = schema.safeParse(value);
  if (r.success) return;
  for (const i of r.error.issues) {
    const path = i.path.join('.');
    if (i.code === 'unrecognized_keys' && /(^|\.)at\.[a-z]+$/.test(path)) {
      for (const key of (i as any).keys) out.push({ code: 'ui.override.unknown_key', params: { file, path, key } });
    } else if (/(^|\.)at$/.test(path) || /(^|\.)at\.[a-z]+$/.test(path)) {
      out.push({ code: 'ui.override.invalid', params: { file, path, message: i.message } });
    } else {
      out.push({ code: 'ui.schema.invalid', params: { file, path, message: i.message } });
    }
  }
}

/** A role's label in the user menu, in characters (G-PCC #380): a few plain words ("Remote coordinator" is 18).
 *  Measured: a short name with two roles of this length fits the header at 600 and 768 px with no sideways scroll
 *  (test/e2e/user-menu-role.spec.ts); a long name or three such roles do not, and the button may take two rows: that
 *  needs an ellipsis on the name, which is the theme's (K-DS). */
export const USER_MENU_ROLE_MAX = 20;

export function validateBundle(b: Bundle): ReasonCode[] {
  const out: ReasonCode[] = [];
  const f = b.files;
  const core = b.core;
  zodIssues('tenant.yaml', Tenant, f.tenant, out);
  zodIssues('navigation.yaml', Navigation, f.navigation, out);
  zodIssues('screens.yaml', Screens, f.screens, out);
  zodIssues('theme.overlay.yaml', ThemeOverlay, f.theme, out);
  if (f.pack && !f.pack.exists) out.push({ code: 'ui.pack.unknown', params: { pack: f.pack.id } });
  if (f.packTheme) zodIssues(`packs/${f.packThemeId}/ui/theme.yaml`, PackTheme, f.packTheme, out);
  out.push(...validateTheme(core.tokens, core.resolver, f.theme, f.packTheme));

  const queries = f.tenant.queries ?? {};
  const commands = new Set<string>(f.tenant.commands ?? []);
  // G-PCM2-BELL: `page.home` is always a route: the address every renderer opens, the principal's landing page
  // (`screens.home` or its variants), so a reference to it (the bell's, a link home) follows each principal's home
  const declared = new Set<string>([...Object.keys(b.pages), ...Object.keys(f.screens.routes ?? {})]);
  const routes = new Set<string>([HOME_ROUTE, ...declared]);
  // Compared by `hostKey`: `help.example.test.` and `help.example.test` are one host, on either side.
  const hosts = new Set<string>((f.tenant.link_hosts ?? []).map((h: string) => hostKey(h)));
  const plugins = new Set<string>(f.tenant.plugins ?? []);
  // A module route the tenant may post to: declared in the core list and mounted by the server (routes manifest).
  const calls = new Set<string>(f.tenant.calls ?? []);
  for (const c of calls)
    if (!core.calls?.[c]?.declared) out.push({ code: 'ui.call.undeclared_route', params: { call: c, route: core.calls?.[c] ? `${core.calls[c].method} ${core.calls[c].path}` : '' } });
  for (const m of f.tenant.modules ?? []) if (!(m in (core.modules ?? {}))) out.push({ code: 'ui.module.unknown', params: { module: String(m) } });
  for (const [block, decl] of Object.entries<any>(f.tenant.plugin_blocks ?? {})) {
    try {
      pluginBlockSchema(decl);
    } catch (e) {
      out.push({ code: 'ui.plugin.bad_props', params: { block, message: (e as Error).message } });
    }
  }
  // k-query-context-args: a query's own args are sent as written, never read from the page scope: the context goes in
  // the args of the page or block that runs the query
  for (const [id, q] of Object.entries<any>(queries))
    for (const [k, v] of Object.entries<any>(q?.args ?? {}))
      if (typeof v === 'string' && v.startsWith(`${CONTEXT_ROOT}.`)) out.push({ code: 'ui.query.fixed_context', params: { query: id, field: k } });
  // Records API: every query must stay inside its entity's blueprint list contract (fields, filters, sort, grouped
  // counts), the same contract the server enforces, read from the pack blueprints.
  const records = f.tenant.api === 'records';
  if (records) {
    for (const [id, q] of Object.entries<any>(queries)) {
      // The agency's settings are not a record: served by the settings API, they have no entity, fields or filters.
      // Nor is the signed-in member's inbox: the inbox read model (GET /v1/inbox) answers its own shape.
      if (q.kind === 'settings' || q.kind === 'inbox') {
        if ((q.fields ?? []).length || Object.keys(q.args ?? {}).length || q.params) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(q.fields?.[0] ?? Object.keys(q.args ?? q.params ?? {})[0]) } });
        continue;
      }
      // The people directory reads a person's four columns from a records list the server serves; the query fixes
      // only equality filters, a sort and a page size, inside that list's contract.
      if (q.kind === 'directory') {
        for (const fl of q.fields ?? []) if (!(DIRECTORY_FIELDS as readonly string[]).includes(fl)) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(fl) } });
        const dc = core.records?.[q.entity];
        if (!dc || !dc.served) {
          out.push({ code: 'ui.query.entity_not_served', params: { query: id, entity: String(q.entity) } });
          continue;
        }
        for (const [k, v] of Object.entries<any>(q.args ?? {})) {
          if (!directoryArg(k)) out.push({ code: 'ui.query.not_filterable', params: { query: id, field: k } });
          else if (k.startsWith('f.') && !dc.list.filter.includes(k.slice(2))) out.push({ code: 'ui.query.not_filterable', params: { query: id, field: k.slice(2) } });
          // a field that must not be empty: `"true"` only, on a field whose kernel operators include is_not_empty
          else if (k.startsWith('is_not_empty.')) {
            const fl = k.slice('is_not_empty.'.length);
            if (v !== 'true' || !dc.list.filter.includes(fl) || !(dc.operators?.[fl] ?? []).includes('is_not_empty')) out.push({ code: 'ui.query.not_filterable', params: { query: id, field: fl } });
          }
          else if (k === 'sort' && !dc.list.sort.includes(String(v).replace(/^-/, ''))) out.push({ code: 'ui.query.not_sortable', params: { query: id, field: String(v).replace(/^-/, '') } });
        }
        if (q.params) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: Object.keys(q.params)[0] ?? '' } });
        continue;
      }
      const c = core.records?.[q.entity];
      if (!c || !c.served) {
        out.push({ code: 'ui.query.entity_not_served', params: { query: id, entity: String(q.entity) } });
        continue;
      }
      const filterable = (x: string) => c.list.filter.includes(x);
      if (q.kind === 'history') {
        for (const fl of q.fields ?? []) if (!(HISTORY_FIELDS as readonly string[]).includes(fl)) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(fl) } });
        continue;
      }
      // A person's onboarding dossier (GET /v1/onboarding/{id}): the steps as the route serves them, nothing else.
      if (q.kind === 'onboarding') {
        for (const fl of q.fields ?? []) if (!(ONBOARDING_FIELDS as readonly string[]).includes(fl)) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(fl) } });
        continue;
      }
      // The meetings a person may book (GET /v1/bookings/open): the route takes no filter and answers its own fields.
      if (q.kind === 'bookings') {
        for (const fl of q.fields ?? []) if (!(BOOKING_FIELDS as readonly string[]).includes(fl)) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(fl) } });
        for (const k of Object.keys(q.args ?? {})) out.push({ code: 'ui.query.not_filterable', params: { query: id, field: k } });
        continue;
      }
      const valuesOf = (g: string) => (g === c.status_field ? c.states : (c.fields[g]?.options ?? []));
      // G-PCW-11: one of the pack's figures over the entity's list (GET /v1/metrics/{entity}/{id}): its value, the two
      // counts it divides (an average or a median: `whole` alone, the records it is taken over), and its value for one
      // category of a field it may be cut by (`<field>__<value>`).
      if (q.kind === 'metric') {
        const m = Object.hasOwn(c.metrics, q.metric ?? '') ? c.metrics[q.metric] : undefined;
        if (!m) {
          out.push({ code: 'ui.query.unknown_metric', params: { query: id, entity: String(q.entity), metric: String(q.metric ?? '') } });
          continue;
        }
        const cut = String(q.args?.by ?? '').split(',').filter(Boolean);
        for (const g of cut) if (!m.by.includes(g)) out.push({ code: 'ui.query.not_a_dimension', params: { query: id, metric: q.metric, field: g } });
        for (const fl of q.fields ?? []) {
          const [g, v] = String(fl).split('__');
          const counted = (fl === 'part' && DIVIDES.has(m.measure)) || (fl === 'whole' && (DIVIDES.has(m.measure) || MEANS.has(m.measure)));
          const known = v === undefined ? fl === 'value' || counted : cut.includes(g) && valuesOf(g).includes(v);
          if (!known) out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(fl) } });
        }
        for (const k of Object.keys(q.args ?? {})) if (k !== 'by' && !metricArg(k)) out.push({ code: 'ui.query.arg_not_taken', params: { query: id, arg: k } });
      } else if (q.metric !== undefined) out.push({ code: 'ui.query.unknown_metric', params: { query: id, entity: String(q.entity), metric: String(q.metric) } });
      for (const fl of q.kind === 'metric' ? [] : (q.fields ?? [])) {
        if (fl in c.fields || c.read.includes(fl) || (q.kind === 'count' && fl === 'count')) continue;
        const [g, v] = String(fl).split('__');
        const values = valuesOf(g);
        if (q.kind === 'count' && v !== undefined && filterable(g) && values.includes(v)) continue;
        out.push({ code: 'ui.query.unknown_field', params: { query: id, field: String(fl) } });
      }
      for (const [k, v] of Object.entries<any>(q.args ?? {})) {
        if (k.startsWith('f.') && !filterable(k.slice(2))) out.push({ code: 'ui.query.not_filterable', params: { query: id, field: k.slice(2) } });
        if (k === 'by' && q.kind !== 'metric') for (const g of String(v).split(',').filter(Boolean)) if (!filterable(g)) out.push({ code: 'ui.query.not_filterable', params: { query: id, field: g } });
        if (k === 'sort' && typeof v === 'string' && !c.list.sort.includes(v.replace(/^-/, ''))) out.push({ code: 'ui.query.not_sortable', params: { query: id, field: v.replace(/^-/, '') } });
        if (k === 'q' && !c.list.search.length) out.push({ code: 'ui.query.no_search', params: { query: id, entity: String(q.entity) } });
      }
    }
  }
  /**
   * The one schema walk (schema/src/walk.ts) as a check: every reference the schema declares must name something the
   * bundle has, every label a translation in every locale, whatever key either sits under. Nothing is pruned here.
   */
  const schemaChecks = (where: string, schema: z.ZodTypeAny, v: unknown, pageData?: Record<string, unknown>) => {
    walkValue(schema, v, {
      ref: (kind, y) => {
        if (kind === 'command' && !commands.has(y)) out.push({ code: 'ui.ref.unknown_command', params: { node: where, command: y } });
        if (kind === 'query' && !(y in queries)) out.push({ code: 'ui.ref.unknown_query', params: { node: where, query: y } });
        if (kind === 'route' && !routes.has(y)) out.push({ code: 'ui.ref.unknown_route', params: { node: where, route: y } });
        if (kind === 'plugin' && !plugins.has(y)) out.push({ code: 'ui.ref.unknown_plugin', params: { node: where, plugin: y } });
        if (kind === 'call' && !calls.has(y)) out.push({ code: 'ui.ref.unknown_call', params: { node: where, call: y } });
        if (kind === 'source' && !(pageData && y in pageData)) out.push({ code: 'ui.ref.unknown_source', params: { node: where, source: y } });
        return true;
      },
      label: (v) => (label(where, v), v),
      // A block's declared hosts (role `host`, e.g. media@1 `hosts`) are in the tenant's link_hosts (ku-2), compared
      // by `hostKey` like every link.
      role: (r, h) => {
        if (r === 'host' && (typeof h !== 'string' || !hosts.has(hostKey(h)))) out.push({ code: 'ui.link.not_allowed', params: { where, href: String(h) } });
      },
    });
  };
  /** Where no renderer evaluates a rule (nodes, tabs, nav, screen variants), it must be compile-time. */
  const staticCel = (where: string, expr: unknown) => {
    if (typeof expr !== 'string' || celCheck(expr)) return;
    const client = [...celRoots(expr)].filter((r) => !COMPILE_TIME_ROOTS.has(r));
    if (client.length) out.push({ code: 'ui.cel.client_root_not_allowed', params: { where, expr, roots: client.join(',') } });
  };
  const label = (where: string, v: any) => {
    if (v && typeof v === 'object' && typeof v.t === 'string')
      for (const l of f.tenant.locales) if (!(v.t in (b.strings[l] ?? {}))) out.push({ code: 'ui.ref.unknown_translation', params: { where, key: v.t, locale: l } });
  };
  const cel = (where: string, expr: unknown) => {
    if (typeof expr !== 'string') return;
    // k-query-context-args: the shell's context is read in args only, never by a rule (CEL has no such root: a rule
    // reading it would be decided at compile time, and always false)
    if (contextReads(expr).length) out.push({ code: 'ui.binding.context_outside_args', params: { where } });
    const err = celCheck(expr);
    if (err) out.push({ code: 'ui.cel.parse_error', params: { where, expr, message: err } });
  };
  const link = (where: string, href: string) => {
    let u: URL | null = null;
    try {
      u = new URL(href);
    } catch {}
    if (!u || u.protocol !== 'https:' || !hosts.has(hostKey(u.hostname))) out.push({ code: 'ui.link.not_allowed', params: { where, href } });
  };
  /** An action's links: a fixed `link` on an allowed https host; a `link_from` (its URL comes from the route's answer)
   * on a read route, for a tenant that says where links may go. */
  const links = (where: string, a: any) => {
    if (a.link) link(where, a.link);
    if (typeof a.link_from === 'string' && typeof a.call === 'string') {
      if (core.calls?.[a.call] && core.calls[a.call].method !== 'GET') out.push({ code: 'ui.link.call_not_get', params: { where, call: a.call } });
      const offered = a.offered?.call;
      if (core.calls?.[offered] && core.calls[offered].method !== 'GET') out.push({ code: 'ui.link.call_not_get', params: { where, call: offered } });
      if (hosts.size === 0) out.push({ code: 'ui.link.no_hosts', params: { where, call: a.call } });
    }
  };
  const action = (where: string, a: any) => {
    if (!a) return;
    schemaChecks(where, Action, a);
    links(where, a);
    cel(where, a.show_if);
  };

  // navigation
  const nav = f.navigation;
  if (!nav.pattern?.compact) out.push({ code: 'ui.nav.pattern_missing', params: { size_class: 'compact' } });
  for (const it of nav.items ?? []) {
    schemaChecks(`nav.${it.id}`, NAV_ITEM, it);
    cel(`nav.${it.id}`, it.show_if);
    staticCel(`nav.${it.id}`, it.show_if);
    if (it.href) link(`nav.${it.id}`, it.href);
    if (it.kind === 'help' && !it.href) out.push({ code: 'ui.nav.help_needs_href', params: { item: it.id } });
  }
  for (const g of nav.groups ?? []) schemaChecks(`nav.groups.${g.id}`, NAV_GROUP, g);
  for (const a of nav.quick_actions ?? []) action('nav.quick_actions', a);
  // the shell's search: every source's query and route must exist, every label a translation in every locale
  if (nav.search) schemaChecks('nav.search', Search, nav.search);
  // a hit's `details` are fields of its own query's rows
  for (const s of nav.search?.sources ?? [])
    for (const field of Array.isArray(s.details) ? s.details : [])
      if (queries[s.query]?.fields && !queries[s.query].fields.includes(field)) out.push({ code: 'ui.ref.unknown_field', params: { node: `nav.search.${s.id}`, field } });
  // the inbox bell: its query and route must exist, and the query is the inbox read model (kind `inbox`)
  // G105: the end-session URL is a link like any other: https on one of the tenant's link_hosts
  if (typeof nav.sign_out?.end_session === 'string') link('nav.sign_out', nav.sign_out.end_session);
  // ADR 036: signing out always stays possible under a blocking popup, so an app that shows popups declares it
  if (nav.popups === true && !nav.sign_out) out.push({ code: 'ui.nav.popups_need_sign_out', params: {} });
  // G-PCL-2: a nav badge counts an inbox query's unread messages or another query's rows
  for (const it of nav.items ?? []) {
    const b = it.badge;
    if (!b || typeof b.query !== 'string' || !(b.query in queries)) continue;
    const inbox = queries[b.query].kind === 'inbox';
    if (b.count === 'to_book') {
      if (queries[b.query].kind !== 'bookings') out.push({ code: 'ui.query.wrong_kind', params: { node: `nav.${it.id}.badge`, query: b.query, kind: 'bookings' } });
      continue;
    }
    if ((b.count ?? 'total') === 'unread' ? !inbox : inbox || queries[b.query].kind === 'metric')
      out.push({ code: 'ui.query.wrong_kind', params: { node: `nav.${it.id}.badge`, query: b.query, kind: (b.count ?? 'total') === 'unread' ? 'inbox' : 'list' } });
  }
  // k-query-context-args: the navigation reads no context (its args are not a page's query args; a mode switch
  // option reading the mode would read itself)
  const navContext = (x: any): void => {
    if (Array.isArray(x)) return x.forEach(navContext);
    if (!x || typeof x !== 'object') return;
    for (const [k, y] of Object.entries(x))
      if (k === 'args' && y && typeof y === 'object') {
        if (Object.values(y).some((v) => typeof v === 'string' && contextReads(v).length)) out.push({ code: 'ui.binding.context_outside_args', params: { where: 'navigation' } });
      } else navContext(y);
  };
  navContext(nav);
  // G-PCC-PW11: an item's contexts name the shell's modes (the mode switch's option ids), each id once
  const modeIds: string[] = (nav.mode_switch?.options ?? []).map((o: any) => o?.id).filter((id: unknown): id is string => typeof id === 'string');
  for (const id of new Set(modeIds.filter((id, i) => modeIds.indexOf(id) !== i)))
    out.push({ code: 'ui.nav.duplicate_mode', params: { node: 'nav.mode_switch', mode: id } });
  for (const it of nav.items ?? [])
    for (const m of Array.isArray(it.contexts) ? it.contexts : [])
      if (!modeIds.includes(m)) out.push({ code: 'ui.nav.unknown_mode', params: { node: `nav.${it.id}`, mode: String(m) } });
  // G-PCC-PW10: the user menu's name is a field of a list query
  if (nav.user_menu) {
    schemaChecks('nav.user_menu', UserMenu, nav.user_menu);
    const nf = nav.user_menu.name_from;
    const q = typeof nf?.query === 'string' ? queries[nf.query] : undefined;
    if (q && (q.kind ?? 'list') !== 'list') out.push({ code: 'ui.query.wrong_kind', params: { node: 'nav.user_menu', query: nf.query, kind: 'list' } });
    else if (q && !(q.fields ?? []).includes(nf.field)) out.push({ code: 'ui.query.unknown_field', params: { query: nf.query, field: String(nf.field) } });
    // G-PCC #380: a label for a role the tenant does not declare would never show; once roles are named, every role
    // is (a reader with two roles reads both), each in a few plain words in every language (a short name and two roles fit the header)
    const labelled = nav.user_menu.roles?.labels;
    if (labelled) {
      for (const r of Object.keys(labelled))
        if (!(f.tenant.roles ?? []).includes(r)) out.push({ code: 'ui.user_menu.unknown_role', params: { role: r } });
      for (const r of f.tenant.roles ?? []) if (!(r in labelled)) out.push({ code: 'ui.user_menu.role_unlabelled', params: { role: r } });
      for (const [r, l] of Object.entries<any>(labelled))
        for (const [locale, strings] of Object.entries<any>(b.strings ?? {})) {
          const text = typeof l === 'string' ? l : typeof l?.t === 'string' ? strings?.[l.t] : undefined;
          if (typeof text === 'string' && (text.trim() === '' || text.length > USER_MENU_ROLE_MAX))
            out.push({ code: 'ui.user_menu.role_label_length', params: { role: r, locale, max: String(USER_MENU_ROLE_MAX) } });
        }
    }
  }
  if (nav.bell) {
    schemaChecks('nav.bell', Bell, nav.bell);
    if (typeof nav.bell.query === 'string' && nav.bell.query in queries && queries[nav.bell.query].kind !== 'inbox')
      out.push({ code: 'ui.query.wrong_kind', params: { node: 'nav.bell', query: nav.bell.query, kind: 'inbox' } });
  }

  // screens
  for (const [route, r] of Object.entries<any>(f.screens.routes ?? {})) {
    const last = r.variants[r.variants.length - 1];
    if (last?.when) out.push({ code: 'ui.screens.no_default', params: { route } });
    for (const v of r.variants) {
      cel(`screens.${route}`, v.when);
      staticCel(`screens.${route}`, v.when);
      if (!b.pages[v.page]) out.push({ code: 'ui.ref.unknown_route', params: { node: `screens.${route}`, route: v.page } });
    }
  }
  // the home itself must be declared: `page.home` as the home is only a page or a route the tenant declares
  if (!declared.has(f.screens.home)) out.push({ code: 'ui.ref.unknown_route', params: { node: 'screens.home', route: f.screens.home } });

  // pages
  for (const [pid, page] of Object.entries<any>(b.pages)) {
    zodIssues(`pages/${pid}`, Page, page, out);
    // the page's own props (title, data) and every node's labels, actions, drawers and repeat sources; block
    // props are walked with their block's schema below
    schemaChecks(pid, Page, page, page.data);
    // a data entry named like a scope root would stand in for it (`params.id` reading a record instead of the route)
    for (const name of Object.keys(page.data ?? {})) if ((SCOPE_ROOTS as readonly string[]).includes(name)) out.push({ code: 'ui.page.data_reserved_name', params: { page: pid, source: name } });
    if (page.data && Object.hasOwn(page.data, CONTEXT_ROOT)) out.push({ code: 'ui.page.data_reserved_name', params: { page: pid, source: CONTEXT_ROOT } });
    // k-query-context-args: an argument reading the shell's context names a key it has (`context.mode`), and the mode
    // is one only with a shell mode switch whose every option has an id (else it is always empty)
    out.push(...contextArgs(pid, page, nav, queries));
    /** Problems of a binding reading the page's record (`<data>.<field>`, G81): `data` a page data entry reading one
     *  record (a query of kind `one`) that returns `field`. */
    const recordField = (where: string, data: string, field: string): ReasonCode[] => {
      const d = page.data && Object.hasOwn(page.data, data) ? page.data[data] : undefined;
      if (!d || (SCOPE_ROOTS as readonly string[]).includes(data)) return [{ code: 'ui.ref.unknown_source', params: { node: where, source: data } }];
      const q = queries[d.query];
      if (!q) return []; // reported as an unknown query
      if (q.kind !== 'one') return [{ code: 'ui.binding.not_a_record', params: { node: where, source: data, query: String(d.query) } }];
      return (q.fields ?? []).includes(field) ? [] : [{ code: 'ui.ref.unknown_field', params: { node: where, field: `${data}.${field}` } }];
    };
    /** Problems of a binding a block reads from the page itself (no row of its own): `params.<name>` a parameter the
     *  page declares, `<data>.<field>` a field of the page's record, or a quoted literal; never `row.`. */
    const pageBinding = (where: string, field: string, v: unknown): ReasonCode[] => {
      if (/^"[^"]*"$|^'[^']*'$/.test(String(v))) return [];
      const [root, name] = String(v).split('.');
      if (root === 'params') return page.params && Object.hasOwn(page.params, name) ? [] : [{ code: 'ui.binding.unknown_param', params: { node: where, field, param: name } }];
      if (root === 'row') return [{ code: 'ui.binding.no_row', params: { node: where, field } }];
      return name !== undefined ? recordField(where, root, name) : [];
    };
    // query budget: what loads with the page and what loads on interaction (pageQueries, below)
    const { page: queryRefs, lazy: lazyRefs, figures = 0 } = pageQueries(page, new Set(Object.keys(queries).filter((k) => FIGURE_KINDS.has(queries[k]?.kind))));
    if (figures > LIMITS.figures) out.push({ code: 'ui.limit.figures', params: { page: pid, count: String(figures), max: String(LIMITS.figures) } });
    if (queryRefs > LIMITS.queries) out.push({ code: 'ui.limit.queries', params: { page: pid, count: String(queryRefs), max: String(LIMITS.queries) } });
    if (lazyRefs > LIMITS.lazy_queries) out.push({ code: 'ui.limit.lazy_queries', params: { page: pid, count: String(lazyRefs), max: String(LIMITS.lazy_queries) } });
    out.push(...repeatProblems(page, queries));
    const blocksById = new Map<string, any>();
    walk(page.layout, (n) => {
      if (n.type === 'block') blocksById.set(n.id, n);
    });
    // k-list-refresh: a refresh action names blocks of this page that read a declared query (what it reads again)
    walk(page.layout, (n) => {
      if (n.type !== 'block') return;
      for (const act of (n.actions ?? []) as any[]) {
        for (const t of Array.isArray(act?.refresh) ? act.refresh : []) {
          const tn = blocksById.get(String(t));
          if (!tn || !readsQuery(tn.props, queries)) out.push({ code: 'ui.refresh.unknown_target', params: { node: `${pid}.${n.id}`, target: String(t) } });
        }
      }
    });
    // A board names what it shows by reading those ids (`in` on the list's key, by parts, page by page): its names
    // lists are list queries (a directory takes no filter, and would name only its first rows), and a key other than
    // the id is one the list filters with `in`
    for (const [id, n] of blocksById)
      if (String(n.block).startsWith('board@'))
        for (const side of ['columns', 'cards'] as const) {
          const sp = n.props?.[side];
          const q = sp ? queries[sp.query] : undefined;
          if (!q) continue;
          const key = String(sp.key ?? 'id');
          const ec = core.records?.[q.entity];
          const p = { node: `${pid}.${id}`, names: side, query: String(sp.query) };
          if ((q.kind ?? 'list') !== 'list') out.push({ code: 'ui.board.names_not_a_list', params: { ...p, kind: String(q.kind) } });
          else if (key !== 'id' && !(ec?.list.filter.includes(key) && (ec.operators[key] ?? []).includes('in'))) out.push({ code: 'ui.board.names_key_not_filterable', params: { ...p, key } });
        }
    // k-dashboard-personal: a personal grid names its own block tiles only, roles the tenant declares, and leaves a
    // tile out of a role's standard (it starts hidden) only when the person may show it again (`hideable`)
    walk(page.layout, (n) => {
      if (n.type !== 'grid' || !n.personal) return;
      const where = `${pid}.${n.id}`;
      const kids: any[] = n.children ?? [];
      if (kids.length > PERSONAL_TILES_MAX) out.push({ code: 'ui.dashboard.too_many_tiles', params: { node: where, count: String(kids.length), max: String(PERSONAL_TILES_MAX) } });
      for (const k of kids) if (k.type !== 'block') out.push({ code: 'ui.dashboard.tile_not_block', params: { node: where, tile: String(k.id) } });
      const tiles = new Set(kids.filter((k) => k.type === 'block').map((k) => String(k.id)));
      const hideable = new Set<string>(n.personal.hideable ?? []);
      for (const id of hideable) if (!tiles.has(id)) out.push({ code: 'ui.dashboard.unknown_tile', params: { node: where, tile: id } });
      for (const [role, list] of Object.entries<any[]>(n.personal.standard ?? {})) {
        if (!(f.tenant.roles ?? []).includes(role)) out.push({ code: 'ui.dashboard.unknown_role', params: { node: where, role } });
        const named = new Set<string>();
        for (const t of list) {
          if (!tiles.has(t.id)) out.push({ code: 'ui.dashboard.unknown_tile', params: { node: where, tile: String(t.id) } });
          else if (named.has(t.id)) out.push({ code: 'ui.dashboard.tile_twice', params: { node: where, role, tile: String(t.id) } });
          named.add(t.id);
        }
        for (const id of tiles) if (!named.has(id) && !hideable.has(id)) out.push({ code: 'ui.dashboard.not_hideable', params: { node: where, role, tile: id } });
      }
    });
    /**
     * Controls bound to tables (`bound_to_targets`): every target is a records list on this page (for a filter bar or
     * panel also a count tile or a chart reading count queries), all of one entity,
     * and a filter bar offers only fields and operators the blueprint's list contract allows for the field's kind
     * (the same rule the server applies, docs/filters.md).
     */
    /** G-PCL-33: per chart, the fields its controls send (a filter bar or panel's fields, a period's field), so a
     *  series' `fields` names only those. */
    const chartControlFields = new Map<string, Set<string>>();
    const sentTo = (t: string, fields: string[]) => {
      const set = chartControlFields.get(t) ?? new Set<string>();
      for (const x of fields) set.add(x);
      chartControlFields.set(t, set);
    };
    const controls = (where: string, blockRef: string, props: any) => {
      if (!records) {
        out.push({ code: 'ui.filter.needs_records_api', params: { node: where, block: blockRef } });
        return;
      }
      const entities = new Set<string>();
      /** G-PCL-33: series that map the control's fields to their own entity's, each checked on that entity */
      const mapped: { target: string; count: number; entity: string; fields: Record<string, string | null> }[] = [];
      for (const t of props.targets ?? []) {
        const tn = blocksById.get(t);
        const q = tn && typeof tn.props?.query === 'string' ? queries[tn.props.query] : undefined;
        // a records list, or for a filter bar or panel a count tile with its own query (G7: tiles over the period the
        // reader picks)
        const list = String(tn?.block).startsWith('table@') && (q?.kind ?? 'list') === 'list';
        const tile = blockRef.startsWith('filter-') && String(tn?.block).startsWith('tile@') && FIGURE_KINDS.has(q?.kind);
        // G-PCL-18: a chart, whose every series ANDs the control's filter to its own count: each series' query (the
        // chart's own unless it names one) counts the control's entity
        const series = String(tn?.block).startsWith('chart@') ? ((tn.props.counts ?? []) as any[]).map((s) => queries[typeof s?.query === 'string' ? s.query : tn.props.query]) : [];
        const chart = blockRef.startsWith('filter-') && q?.kind === 'count' && series.length > 0 && series.every((sq) => sq?.kind === 'count');
        if (!tn || !q || !(list || tile || chart)) {
          out.push({ code: 'ui.filter.unknown_target', params: { node: where, target: String(t) } });
          continue;
        }
        entities.add(String(q.entity));
        if (chart) sentTo(String(t), (props.fields ?? []).map(fieldOf));
        if (chart)
          series.forEach((sq, i) => {
            const fields = tn.props.counts[i]?.fields;
            if (fields && typeof fields === 'object' && Object.keys(fields).length) mapped.push({ target: String(t), count: i, entity: String(sq.entity), fields });
            else entities.add(String(sq.entity));
          });
      }
      if (entities.size > 1) out.push({ code: 'ui.filter.target_entity_mismatch', params: { node: where, entities: [...entities].sort().join(',') } });
      const entity = [...entities][0];
      const c = entity ? core.records?.[entity] : undefined;
      if (!c) return;
      // G-PCW-40: what a bulk action asks or fixes is one of its command's inputs, or a field the entity's update
      // takes; an update action needs an entity that has one
      if (blockRef === 'bulk-bar@1')
        for (const a of props.actions ?? []) {
          const command = typeof a.command === 'string' ? a.command.split('.') : [];
          if (command.length && command[0] !== entity) out.push({ code: 'ui.bulk.command_entity_mismatch', params: { node: where, command: a.command, entity } });
          if (a.update && !c.update) out.push({ code: 'ui.bulk.no_update', params: { node: where, entity } });
          // G-PCW-53: a call takes the picked rows as its `ids`, and is about the table's own entity
          const call = a.call ? core.calls?.[a.call] : undefined;
          if (call && !call.input.some((i) => i.name === 'ids' && i.type === 'list')) out.push({ code: 'ui.bulk.call_without_ids', params: { node: where, call: String(a.call) } });
          if (call && call.entity !== entity) out.push({ code: 'ui.bulk.call_entity_mismatch', params: { node: where, call: String(a.call), entity } });
          // G-PCW-66: the bar draws and sends what a call asks as typed from its input, a text, a day, a choice or a yes/no;
          // any other input (a number, a time, a list, a reference, one sent under an object) is the route form's to ask
          for (const x of call ? (a.ask ?? []) : []) {
            const i = call!.input.find((y) => y.name === String(x.field));
            if (i && (!BULK_CALL_ASKS.includes(i.type) || i.under !== undefined || i.widget !== undefined)) out.push({ code: 'ui.bulk.call_input_not_asked', params: { node: where, call: String(a.call), field: String(x.field), type: i.type } });
          }
          // G-PCW-51: an action's rule over each picked row is CEL as a row action's
          cel(`${where}.${a.update ? 'update' : String(a.call ?? a.command)}`, a.show_if);
          const takes: string[] = a.update ? (c.update ?? []) : call ? call.input.filter((i) => i.name !== 'ids').map((i) => i.name) : (c.commands[command[1]]?.inputs ?? []);
          for (const field of [...(a.ask ?? []).map((x: any) => String(x.field)), ...Object.keys(a.values ?? {})])
            if (!takes.includes(field)) out.push({ code: a.update ? 'ui.bulk.not_updatable' : 'ui.bulk.unknown_input', params: { node: where, field, action: a.update ? 'update' : String(a.call ?? a.command) } });
          // G-PCW-50: a reference is asked with a picker of its target, never as a text box; a picker asks only one
          for (const x of a.ask ?? []) {
            const cc = a.update ? undefined : c.commands[command[1]];
            const target = a.update ? c.fields[x.field]?.ref : cc?.refs[x.field];
            // a call's ask is typed from its own input (G-PCW-66), so `multiline` is refused there as anywhere
            const type = call ? call.input.find((y) => y.name === String(x.field))?.type : a.update ? c.fields[x.field]?.type : cc?.types[x.field];
            const p = { node: where, field: String(x.field) };
            // one list for every picked row (k-bulk-picker-r2): a single reference (a list of references is not asked),
            // and a source that depends on a field of the row only where the command fixes that field, or where the
            // picker reads the picked rows (`rows: every`, G-PCW-57)
            const fc = a.update ? c.fields[x.field] : cc?.refFields[x.field] ? c.fields[cc.refFields[x.field]] : undefined;
            // `$roles` is the caller's (ADR 035): resolved once by the server, the same list for every row
            const byRow = (fc?.depends ?? []).filter((on) => !on.startsWith('$') && !cc?.fixed.includes(on));
            if (target && fc?.list) out.push({ code: 'ui.bulk.ref_list_not_asked', params: p });
            else if (target && byRow.length && x.picker?.rows === 'every') {
              // allowed (G-PCW-57): the picker reads the picked rows and offers what fits each of them; the server
              // still judges each item
            }
            else if (target && byRow.length) out.push({ code: 'ui.bulk.ref_depends_on_row', params: { ...p, on: byRow.join(',') } });
            if (target && !x.picker) out.push({ code: 'ui.bulk.ref_needs_picker', params: p });
            if (x.picker && !target && takes.includes(x.field)) out.push({ code: 'ui.bulk.picker_not_a_ref', params: p });
            const pq = x.picker ? queries[x.picker.query] : undefined;
            if (x.picker && target && (!pq || pq.entity !== target || (pq.kind ?? 'list') !== 'list')) out.push({ code: 'ui.bulk.picker_wrong_query', params: { ...p, query: String(x.picker.query), entity: target } });
            // the picker searches its list and draws each record by the target's display, as a form's picker does
            else if (x.picker && target && pq) {
              const tc = core.records?.[target];
              if (!tc?.list.search.length) out.push({ code: 'ui.query.no_search', params: { query: String(x.picker.query), entity: target } });
              for (const need of ['id', ...(tc?.display ?? [])]) if (!(pq.fields ?? []).includes(need)) out.push({ code: 'ui.form.picker_missing_field', params: { node: where, query: String(x.picker.query), field: need } });
            }
            if (x.multiline && type !== undefined && type !== 'text') out.push({ code: 'ui.bulk.multiline_not_text', params: p });
          }
        }
      /** G-PCL-33: the operators each control field sends, for the series that map it */
      const emitted = new Map<string, string[]>();
      for (const fl of props.fields ?? []) {
        const name = fieldOf(fl);
        const fc = c.fields[name];
        // A stored field or a read-model column (computed, count: G87) filters with the operators the kernel lists.
        const ops: string[] = fc || c.read.includes(name) ? (c.operators[name] ?? []) : [];
        if (!ops.length) {
          out.push({ code: 'ui.filter.not_filterable', params: { node: where, field: name } });
          continue;
        }
        if (typeof fl !== 'object') {
          emitted.set(name, ops);
          continue;
        }
        // labels were checked by the walk; the operators each field emits: a bar's chosen ones, or the one a panel
        // widget's kind maps to
        // G-PCA-17: a panel's `op` belongs to its text widget only
        if (fl.op !== undefined && fl.kind !== 'text') out.push({ code: 'ui.filter.op_without_text', params: { node: where, field: name, kind: String(fl.kind) } });
        // a panel's `options` narrows its chips only (a family page lists the states it may show)
        if (fl.options !== undefined && fl.kind !== 'chips') out.push({ code: 'ui.filter.options_without_chips', params: { node: where, field: name, kind: String(fl.kind) } });
        // G-PCW-19: named number ranges over a date would send numbers as days; a date is the one shape served
        // `relative` (docs/filters.md), so the kernel's own operators tell it apart, a read-model column included
        if (fl.kind === 'ranges' && ops.includes('relative')) out.push({ code: 'ui.filter.ranges_not_number', params: { node: where, field: name } });
        // the kernel lists the values in use of a stored text or reference, of a field that holds several of them
        // (a multi-select, a list of references), and of a looked-up text (docs/filters.md:
        // the one looked-up value served `starts_with`): any other field would draw a widget whose every read is refused
        const listed = fc ? fc.ref || fc.type === 'text' || (fc.type === 'json' && fc.options.length > 0) : c.looked.includes(name) && ops.includes('starts_with');
        if (fl.kind === 'values' && !listed) out.push({ code: 'ui.filter.values_not_listed', params: { node: where, field: name } });
        const panelOp = fl.kind === 'text' ? (fl.op ?? FILTER_PANEL_OP.text) : fl.kind && Object.hasOwn(FILTER_PANEL_OP, fl.kind) ? FILTER_PANEL_OP[fl.kind as keyof typeof FILTER_PANEL_OP] : undefined;
        // G-PCL-23: chips over a multi-select (the kernel serves `contains_any` there, never `in`) send `contains_any`,
        // as the renderers do. A list of references is served `contains_any` too, but its chips are not drawn (a
        // reference reads as `refs`): they keep `in` and are refused. The values in use of either are.
        const sent = (fl.kind === 'values' || (fl.kind === 'chips' && !fc?.ref)) && ops.includes('contains_any') ? 'contains_any' : panelOp;
        // as the renderers send it: a bar's chosen operators, else every one its field takes; a panel widget's one, and
        // "is set" or "is empty" for a yes or no over a reference
        emitted.set(name, fl.ops ?? (fl.kind === undefined ? ops : fl.kind === 'yes_no' && fc?.ref ? ['is_not_empty', 'is_empty'] : sent ? [sent] : []));
        // a list of references is never asked `eq`: its yes or no is judged by the two it sends
        const asked = fl.kind === 'yes_no' && fc?.ref && fc.type === 'json' ? ['is_not_empty', 'is_empty'] : sent ? [sent] : [];
        for (const op of fl.ops ?? asked) {
          if (ops.includes(op)) continue;
          out.push({ code: op === 'contains' ? 'ui.filter.not_searchable' : 'ui.filter.bad_operator', params: { node: where, field: name, op: String(op) } });
        }
        // Options of a reference come from a list of the referenced entity (not another entity's ids).
        if (fl.query && fl.query in queries) {
          const oq = queries[fl.query];
          if (!fc?.ref || oq.entity !== fc.ref) out.push({ code: 'ui.filter.options_entity_mismatch', params: { node: where, field: name, query: fl.query } });
          for (const k of [fl.value ?? 'id', fl.option_label ?? 'name']) if (!(oq.fields ?? []).includes(k)) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: k } });
        }
      }
      // G-PCL-33: a series that maps fields is sent every field of the control under its own name, with the operators
      // the control sends, so each takes them on the series' own entity (the server judges the filter again)
      for (const m of mapped) {
        const sc = core.records?.[m.entity];
        for (const fl of props.fields ?? []) {
          const name = fieldOf(fl);
          const p = { node: where, target: m.target, count: String(m.count) };
          const own = m.fields[name];
          if (own === undefined) {
            out.push({ code: 'ui.filter.series_field_unmapped', params: { ...p, field: name } });
            continue;
          }
          // G-PCL-34: left out, the series is not sent this field: nothing to check on its entity
          if (own === null) continue;
          if (!sc) continue;
          const ops: string[] = sc.fields[own] || sc.read.includes(own) ? (sc.operators[own] ?? []) : [];
          if (!ops.length) {
            out.push({ code: 'ui.filter.series_not_filterable', params: { ...p, field: own, entity: m.entity } });
            continue;
          }
          // the operators the control's field sends, as worked out above; a control field the control's entity cannot
          // filter was refused
          const emits = emitted.get(name) ?? [];
          for (const op of emits) if (!ops.includes(op)) out.push({ code: 'ui.filter.series_bad_operator', params: { ...p, field: own, entity: m.entity, op: String(op) } });
          // the values the control sends fit the series' field: the same type (a day is no timestamp), the same
          // reference target (ids of another entity never match: the series would count nothing), options that hold
          // every option the control offers
          const cf = c.fields[name];
          const sf = sc.fields[own];
          const why = !cf || !sf ? null : cf.ref || sf.ref ? (cf.ref !== sf.ref ? 'ref' : null) : cf.type !== sf.type ? 'type' : (cf.options ?? []).some((o) => !(sf.options ?? []).includes(o)) ? 'options' : null;
          if (why) out.push({ code: 'ui.filter.series_field_mismatch', params: { ...p, field: own, entity: m.entity, why } });
        }
      }
    };
    /**
     * `timeframe@1` (f-stats-period): each target is a count tile, a chart or a records list of this page, of any
     * entity; the date field it narrows on (`fields`, else `field`) takes `relative` for that entity (for a chart,
     * the entity of every series). A tile that compares is the target of a period. A target that names no block is a
     * count or a figure of the page's data, which every block that reads it follows.
     */
    const timeframeTargets = new Set<string>();
    const timeframe = (where: string, props: any) => {
      if (!records) return void out.push({ code: 'ui.filter.needs_records_api', params: { node: where, block: 'timeframe@1' } });
      for (const t of props.targets ?? []) {
        const tn = blocksById.get(t);
        const kind = (q: string | undefined) => (q && queries[q] ? (queries[q].kind ?? 'list') : undefined);
        const block = String(tn?.block);
        const entry: string | undefined = tn ? undefined : page.data?.[t]?.query;
        const field = String(props.fields?.[t] ?? props.field);
        // a chart: its query and every series' (G-PCL-33: `counts`), each on its own date field when the series maps
        // the period's field to one of its entity
        // (the chart's own query is a count, as a target's; its date is checked only where a series reads it)
        const reads: { q: string; field: string; out?: boolean }[] = !tn
          ? entry ? [{ q: entry, field }] : []
          : block.startsWith('chart@')
            ? ((tn.props.counts ?? []) as any[]).map((s) => ({ q: s?.query ?? tn.props.query, field: String(s?.fields?.[field] ?? field), out: s?.fields?.[field] === null }))
            : [{ q: tn.props?.query, field }];
        const qs = block.startsWith('chart@') ? [tn.props.query, ...reads.map((r) => r.q)] : reads.map((r) => r.q);
        const ok = (entry !== undefined && FIGURE_KINDS.has(kind(entry))) || (block.startsWith('tile@') && FIGURE_KINDS.has(kind(qs[0]))) || (block.startsWith('chart@') && qs.every((q) => kind(q) === 'count')) || (block.startsWith('table@') && kind(qs[0]) === 'list');
        if (!ok) {
          out.push({ code: 'ui.filter.unknown_target', params: { node: where, target: String(t) } });
          continue;
        }
        // the period would narrow both
        if (tn && page.data && Object.hasOwn(page.data, t)) out.push({ code: 'ui.timeframe.two_targets', params: { node: where, target: String(t) } });
        // one period per target: a second would silently win over the first (rev8 #528)
        if (timeframeTargets.has(t)) out.push({ code: 'ui.timeframe.two_periods', params: { node: where, target: String(t) } });
        timeframeTargets.add(t);
        if (block.startsWith('chart@')) sentTo(String(t), [field]);
        const seen = new Set<string>();
        for (const r of reads) {
          // G-PCL-34: a series that leaves the period out reads no date
          if (r.out) continue;
          const e = String(queries[r.q].entity);
          if (seen.has(`${e}.${r.field}`)) continue;
          seen.add(`${e}.${r.field}`);
          const c = core.records?.[e];
          if (c && !(c.operators[r.field] ?? []).includes('relative')) out.push({ code: 'ui.timeframe.bad_field', params: { node: where, target: String(t), field: r.field, entity: e } });
        }
      }
      for (const t of Object.keys(props.fields ?? {})) if (!(props.targets ?? []).includes(t)) out.push({ code: 'ui.filter.unknown_target', params: { node: where, target: t } });
    };
    /**
     * Tabs as filter presets (G64): one tab holding the table, a records list of the page; each preset's `where` uses
     * only fields and operators the list's filter contract allows (the filter bar's rule).
     */
    const presets = (n: any) => {
      const where = n.id;
      if ((n.tabs ?? []).length !== 1) out.push({ code: 'ui.tabs.presets_one_tab', params: { node: where, count: String((n.tabs ?? []).length) } });
      for (const p of n.presets.items ?? []) {
        if (ids.has(p.id)) out.push({ code: 'ui.node.duplicate_id', params: { page: pid, node: p.id } });
        ids.add(p.id);
      }
      let tn: any;
      walk({ type: 'stack', id: '', children: n.tabs?.[0]?.children ?? [] }, (x) => void (x.type === 'block' && x.id === n.presets.target && (tn = x)));
      const q = tn && typeof tn.props?.query === 'string' ? queries[tn.props.query] : undefined;
      if (!records || !tn || !String(tn.block).startsWith('table@') || !q || (q.kind ?? 'list') !== 'list') {
        out.push({ code: 'ui.filter.unknown_target', params: { node: where, target: String(n.presets.target) } });
        return;
      }
      const c = core.records?.[String(q.entity)];
      if (!c) return;
      const terms = (w: any): any[] => (!w ? [] : Array.isArray(w.and) ? w.and.flatMap(terms) : Array.isArray(w.or) ? w.or.flatMap(terms) : [w]);
      for (const p of n.presets.items ?? [])
        for (const t of terms(p.where)) {
          const ops: string[] = c.fields[t.field] || c.read.includes(t.field) ? (c.operators[t.field] ?? []) : [];
          if (!ops.length) out.push({ code: 'ui.filter.not_filterable', params: { node: `${where}.${p.id}`, field: String(t.field) } });
          else if (!ops.includes(t.op)) out.push({ code: 'ui.filter.bad_operator', params: { node: `${where}.${p.id}`, field: String(t.field), op: String(t.op) } });
        }
    };
    const ids = new Set<string>();
    let maxDepth = 0;
    let blocks = 0;
    walk(page.layout, (n, depth) => {
      maxDepth = Math.max(maxDepth, depth);
      if (ids.has(n.id)) out.push({ code: 'ui.node.duplicate_id', params: { page: pid, node: n.id } });
      ids.add(n.id);
      cel(n.id, n.show_if);
      staticCel(`node ${n.id}`, n.show_if);
      if (n.type === 'tabs') {
        if ((n.tabs ?? []).length > LIMITS.tabs) out.push({ code: 'ui.limit.tabs', params: { node: n.id, count: String(n.tabs.length), max: String(LIMITS.tabs) } });
        for (const t of n.tabs ?? []) {
          cel(t.id, t.show_if);
          staticCel(`tab ${t.id}`, t.show_if);
          if (ids.has(t.id)) out.push({ code: 'ui.node.duplicate_id', params: { page: pid, node: t.id } });
          ids.add(t.id);
        }
        if (n.presets) presets(n);
      }
      if (n.type !== 'block') return;
      blocks++;
      const check = (blockRef: string, props: any, where: string) => {
        if (blockRef.startsWith('plugin:') && !(blockRef in (f.tenant.plugin_blocks ?? {}))) {
          out.push({ code: 'ui.plugin.no_schema', params: { node: where, block: blockRef } });
          return;
        }
        const schema = blockSchema(b, blockRef);
        if (!schema || (!(blockRef in core.blocks) && !blockRef.startsWith('plugin:'))) {
          out.push({ code: 'ui.ref.unknown_block', params: { node: where, block: blockRef } });
          return;
        }
        zodIssues(`pages/${pid}#${where}`, schema, props, out);
        schemaChecks(where, schema, props, page.data);
        if (blockRef === 'timeframe@1') timeframe(where, props);
        else if (core.blocks[blockRef]?.bound_to_targets) controls(where, blockRef, props);
        // The directory block lists a directory query, nothing else (a records list has its own blocks).
        if (blockRef === 'directory@1' && typeof props.query === 'string' && props.query in queries && queries[props.query].kind !== 'directory')
          out.push({ code: 'ui.query.wrong_kind', params: { node: where, query: props.query, kind: 'directory' } });
        // The onboarding block shows a dossier, which only a query of kind `onboarding` reads.
        if (blockRef === 'onboarding@1' && typeof props.query === 'string' && props.query in queries && queries[props.query].kind !== 'onboarding')
          out.push({ code: 'ui.query.wrong_kind', params: { node: where, query: props.query, kind: 'onboarding' } });
        // A contact proof reads one record (the reader's own), and proves one of its entity's `unique_contacts` with the
        // column of its proof read too: anything else could never be proved, or never show that it was.
        if (blockRef === 'contact-proof@1' && typeof props.query === 'string' && props.query in queries) {
          const q = queries[props.query];
          const proof = core.records?.[q.entity]?.contacts?.[props.field];
          if (q.kind !== 'one') out.push({ code: 'ui.query.wrong_kind', params: { node: where, query: props.query, kind: 'one' } });
          if (!proof) out.push({ code: 'ui.contact.not_provable', params: { node: where, entity: String(q.entity), field: String(props.field) } });
          for (const need of proof ? ['id', props.field, proof] : []) if (!(q.fields ?? []).includes(need)) out.push({ code: 'ui.query.missing_field', params: { node: where, query: props.query, field: need } });
        }
        // ...and lists a person by their id and name: a query that leaves either out would list nobody
        if (blockRef === 'directory@1' && queries[props.query]?.kind === 'directory')
          for (const need of ['id', 'display_name']) if (!(queries[props.query].fields ?? []).includes(need)) out.push({ code: 'ui.query.missing_field', params: { node: where, query: props.query, field: need } });
        // A route form lays out only inputs the route takes.
        if ((blockRef === 'route-form@1' || blockRef === 'route-form@2') && typeof props.call === 'string') {
          const names = new Set((core.calls?.[props.call]?.input ?? []).map((i) => i.name));
          for (const i of props.inputs ?? []) if (!names.has(i)) out.push({ code: 'ui.call.unknown_input', params: { node: where, call: props.call, input: String(i) } });
          // a call nobody wrote an entry for has no words of its own: the pack that asks its inputs says them
          if (core.calls?.[props.call]?.generated)
            for (const i of props.inputs ?? names) if (!(i in (props.values ?? {})))
              for (const l of f.tenant.locales) if (!(`call.${props.call}.${i}` in (b.strings[l] ?? {}))) out.push({ code: 'ui.call.no_words', params: { node: where, call: props.call, input: String(i), locale: l } });
          // a source feeds a `ref` or a `list` input of the route; a list holds the ids of the records it picks
          const refs = new Set((core.calls?.[props.call]?.input ?? []).filter((i) => i.type === 'ref' || i.type === 'list').map((i) => i.name));
          for (const k of Object.keys(props.sources ?? {})) if (!refs.has(k)) out.push({ code: 'ui.call.unknown_input', params: { node: where, call: props.call, input: k } });
          const lists = (core.calls?.[props.call]?.input ?? []).filter((i) => i.type === 'list').map((i) => i.name);
          for (const k of lists) if (props.sources?.[k] && props.sources[k].value !== 'id') out.push({ code: 'ui.call.list_source_id', params: { node: where, call: props.call, input: k } });
          // Fixed inputs (`values`, G56): each an input of the route, never laid out (the form cannot change it), read
          // from a parameter the page declares or a literal (a call form has no record: no `row.`).
          for (const [k, v] of Object.entries<any>(props.values ?? {})) {
            if (!names.has(k)) out.push({ code: 'ui.call.unknown_input', params: { node: where, call: props.call, input: k } });
            if ((props.inputs ?? []).includes(k)) out.push({ code: 'ui.call.fixed_input_laid_out', params: { node: where, call: props.call, input: k } });
            const [from, param] = String(v).split('.');
            const declared = !!page.params && Object.hasOwn(page.params, param);
            if (from === 'params' && !declared) out.push({ code: 'ui.form.value_unknown_param', params: { node: where, field: k, param } });
            if (from === 'row') out.push({ code: 'ui.form.value_no_row', params: { node: where, field: k } });
          }
          // Start values (`start_values`, G-PCW-12): each an input the form lays out and the reader can change, typed or
          // chosen in place (never picked from records), read as a fixed one is.
          for (const [k, v] of Object.entries<any>(props.start_values ?? {})) {
            const laid = names.has(k) && (!props.inputs || props.inputs.includes(k)) && !Object.hasOwn(props.values ?? {}, k);
            if (!laid || refs.has(k)) out.push({ code: names.has(k) ? 'ui.call.start_not_editable' : 'ui.call.unknown_input', params: { node: where, call: props.call, input: k } });
            const [from, param] = String(v).split('.');
            if (from === 'params' && !(page.params && Object.hasOwn(page.params, param))) out.push({ code: 'ui.form.value_unknown_param', params: { node: where, field: k, param } });
            if (from === 'row') out.push({ code: 'ui.form.value_no_row', params: { node: where, field: k } });
          }
          // the column sent and the column shown are columns of the source's query
          for (const src of Object.values<any>(props.sources ?? {})) {
            const cols = queries[src?.query]?.fields;
            if (cols) for (const col of [src.value, src.label]) if (!cols.includes(col)) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: String(col) } });
          }
        }
        // A list narrowed to the page's record (`filter_from`, G81): it runs its own query (a page data entry is read
        // once, with the page), each key a field the list filters by, each value one the page reads: a field of the
        // page's record, a parameter it declares or a literal; never a row of the list itself.
        if (props.filter_from && typeof props.filter_from === 'object') {
          const lq = typeof props.query === 'string' ? queries[props.query] : undefined;
          if (!lq || props.source !== undefined || (lq.kind ?? 'list') !== 'list') out.push({ code: 'ui.table.filter_from_needs_list', params: { node: where } });
          // the records API filters by the blueprint's list contract; a preview (mock) tenant filters the rows of the
          // list query, so the key is one of its fields
          const lc = records && lq ? core.records?.[lq.entity] : undefined;
          for (const [k, v] of Object.entries<any>(props.filter_from)) {
            const filterable = lc ? lc.list.filter.includes(k) : !!lq && (lq.fields ?? []).includes(k);
            if (lq && !filterable) out.push({ code: 'ui.query.not_filterable', params: { query: String(props.query), field: k } });
            out.push(...pageBinding(where, k, v));
          }
        }
        // G-PCW-24: a table's own filter draws its field's choices, yes/no or a text box; a field with none of them (a
        // number or a date, a reference without a query) has no control there and is refused (a filter bar draws a
        // range). A field the list does not filter by is refused as a query's is.
        if (blockRef.startsWith('table@') && records && Array.isArray(props.filters)) {
          const lq = typeof props.query === 'string' ? queries[props.query] : undefined;
          const lc = lq ? core.records?.[lq.entity] : undefined;
          for (const fl of lc ? props.filters : []) {
            const name = String(fl.field);
            const ops = lc!.operators[name] ?? [];
            if (!lc!.list.filter.includes(name)) {
              out.push({ code: 'ui.query.not_filterable', params: { query: String(props.query), field: name } });
              continue;
            }
            const fc = lc!.fields[name];
            const choices = lc!.status_field === name ? lc!.states.length : (fc?.options.length ?? 0);
            if (tableFilterControl(fl, choices, !!fc?.ref, ops) === null) out.push({ code: 'ui.table.filter_no_control', params: { node: where, field: name } });
          }
        }
        // the row an order block marks (`highlight`) is read from the page the same way: a parameter, the page's
        // record or a literal
        if (blockRef === 'order@1' && props.highlight !== undefined) out.push(...pageBinding(where, 'highlight', props.highlight));
        // ... and so are the shares a quiz is passed by
        if (blockRef === 'quiz@1') for (const k of ['pass_from', 'trophy_from']) if (props[k] !== undefined) out.push(...pageBinding(where, k, props[k]));
        // G-PCA-14: an import's fixed list of options goes only to a multi-select field of its entity, each item one
        // of its options (as a records form's, G-PCA-1)
        if (blockRef === 'import@1' && records && typeof props.command === 'string') {
          const rc = core.records?.[props.command.split('.')[0]];
          for (const [k, v] of Object.entries<any>(props.values ?? {})) {
            if (!Array.isArray(v) || !rc) continue;
            const fm = rc.fields[k];
            if (!fm) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: k } });
            else if (!(fm.type === 'json' && fm.options.length > 0)) out.push({ code: 'ui.import.value_list_not_multiple', params: { node: where, field: k } });
            else for (const o of v) if (!fm.options.includes(o)) out.push({ code: 'ui.import.value_not_option', params: { node: where, field: k, value: String(o) } });
          }
        }
        let fields: string[] | null = null;
        if (props.query && props.query in queries) fields = queries[props.query].fields;
        if (props.source && page.data?.[props.source]) fields = queries[page.data[props.source].query]?.fields ?? null;
        const fieldRefs: string[] = [];
        for (const c of Array.isArray(props.columns) ? props.columns : []) fieldRefs.push(fieldOf(c));
        for (const s of props.sections ?? []) for (const x of s.fields ?? []) fieldRefs.push(fieldOf(x));
        // G-UIK-2: a row's details show only fields the list's own query returns (no extra request)
        for (const s of props.row_detail?.sections ?? []) for (const x of s.fields ?? []) fieldRefs.push(fieldOf(x));
        if (props.title && typeof props.title === 'string' && blockRef.startsWith('detail')) fieldRefs.push(props.title);
        // a detail's subtitle names fields; a page header's is a label (G102)
        if (blockRef.startsWith('detail@') && Array.isArray(props.subtitle)) for (const x of props.subtitle) fieldRefs.push(x);
        if (blockRef.startsWith('tile')) fieldRefs.push(props.value, ...(props.caption_values ?? []));
        if (blockRef.startsWith('tile')) {
          const tq = queries[props.query ?? page.data?.[props.source]?.query];
          // A share is 0.75 unless the tile says how to write it; its own args narrow the read, never cut it again.
          if (tq?.kind === 'metric') {
            if (!props.format && DIVIDES.has(core.records?.[tq.entity]?.metrics[tq.metric]?.measure ?? '')) out.push({ code: 'ui.tile.figure_format', params: { node: where, metric: String(tq.metric) } });
            for (const k of Object.keys(props.args ?? {})) if (!metricArg(k)) out.push({ code: 'ui.query.arg_not_taken', params: { query: String(props.query ?? props.source), arg: k } });
          }
          if (props.caption_values && tq && !FIGURE_KINDS.has(tq.kind)) out.push({ code: 'ui.tile.caption_values', params: { node: where, text: String(tq.kind ?? 'list') } });
          // The caption names the figures it quotes, in every language, and only those: anything else would show as
          // written, braces and all.
          const texts: string[] = props.caption === undefined ? [''] : typeof props.caption === 'string' ? [props.caption] : (f.tenant.locales as string[]).map((l) => b.strings[l]?.[props.caption?.t] ?? '');
          const names = (xs: string[]) => [...new Set(xs)].sort().join(',');
          for (const text of texts)
            if (names([...text.matchAll(/\{(\w+)\}/g)].map((x) => x[1])) !== names(props.caption_values ?? [])) out.push({ code: 'ui.tile.caption_values', params: { node: where, text } });
        }
        // a banner bound to a record (notice@2): one record, a condition at least, and a text that names, in every
        // language, only fields its query returns (`{left}` counts down to `until`)
        if (blockRef === 'notice@2') {
          const nq = queries[props.query ?? page.data?.[props.source]?.query];
          const nf = nq ? core.records?.[nq.entity]?.fields : undefined;
          if (nq?.kind !== 'one') out.push({ code: 'ui.notice.not_one_record', params: { node: where } });
          if (!props.when && !props.from && !props.until) out.push({ code: 'ui.notice.no_condition', params: { node: where } });
          for (const at of [props.from, props.until]) {
            if (!at) continue;
            fieldRefs.push(at.field);
            if (nf?.[at.field] && nf[at.field].type !== 'timestamp') out.push({ code: 'ui.notice.not_a_time', params: { node: where, field: at.field } });
          }
          if (props.when) {
            const wf = nf?.[props.when.field];
            const rc = nq ? core.records?.[nq.entity] : undefined;
            const values: string[] = rc?.status_field === props.when.field ? rc!.states : (wf?.options ?? []);
            fieldRefs.push(props.when.field);
            if (values.length) for (const v of props.when.is) if (!values.includes(String(v))) out.push({ code: 'ui.notice.value_not_option', params: { node: where, field: props.when.field, value: String(v) } });
          }
          const texts: string[] = typeof props.label === 'string' ? [props.label] : (f.tenant.locales as string[]).map((l) => b.strings[l]?.[props.label?.t] ?? '');
          for (const text of texts) for (const [, name] of text.matchAll(/\{(\w+)\}/g)) if (name !== 'left') fieldRefs.push(name);
          if (texts.some((x) => x.includes('{left}')) && !props.until) out.push({ code: 'ui.notice.left_without_until', params: { node: where } });
          for (const k of Object.keys(props.formats ?? {})) fieldRefs.push(k);
        }
        // G40: a page header's title placeholders read fields of the row `title_from` binds (a query or a page data
        // entry, never neither), and a fallback title shows while that row is absent, refused or missing a value
        // a fallback without `title_from` would replace the written title for everyone: the author meant a binding
        if (blockRef.startsWith('page-header@') && !props.title_from && props.title_fallback !== undefined) out.push({ code: 'ui.page_header.title_fallback_unbound', params: { node: where } });
        if (blockRef.startsWith('page-header@') && props.title_from) {
          const tf = props.title_from;
          if (tf.source === undefined && tf.query === undefined) out.push({ code: 'ui.page_header.title_from_unbound', params: { node: where } });
          if (props.title_fallback === undefined) out.push({ code: 'ui.page_header.title_fallback_missing', params: { node: where } });
          const cols = tf.query ? queries[tf.query]?.fields : tf.source ? queries[page.data?.[tf.source]?.query]?.fields : undefined;
          if (cols) for (const fr of Object.values<string>(tf.params ?? {})) if (!cols.includes(fr.split('.')[0])) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: fr } });
        }
        if (blockRef.startsWith('compare@')) for (const f of [props.heading, props.subheading]) if (f) fieldRefs.push(fieldOf(f));
        if (blockRef.startsWith('quiz@')) for (const f of [props.fields?.question, ...(props.fields?.answers ?? []), props.fields?.right, props.fields?.explanation]) if (f) fieldRefs.push(f);
        if (props.label_field) fieldRefs.push(props.label_field);
        if (typeof props.zone_field === 'string') fieldRefs.push(props.zone_field);
        if (typeof props.picture === 'string') {
          fieldRefs.push(props.picture);
          // k-person-picture: a picture is a file field of the record; any other field would always show the initials
          const pf = props.query ? core.records?.[queries[props.query]?.entity]?.fields?.[props.picture] : undefined;
          if (pf && pf.type !== 'file') out.push({ code: 'ui.detail.picture_not_file', params: { node: where, field: props.picture } });
        }
        if (props.card) fieldRefs.push(props.card.title, ...(props.card.meta ?? []), ...(props.card.badge ? [props.card.badge] : []));
        if (props.event) fieldRefs.push(props.event.title, props.event.start, props.event.end);
        if (fields) for (const fr of fieldRefs) if (!fields.includes(fr.split('.')[0])) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: fr } });
        // The open meetings answer no control but the page: a search, a filter, a sort or an export would do nothing, or
        // read the entity's records instead.
        if (props.query && queries[props.query]?.kind === 'bookings') {
          const sorts = (props.columns ?? []).some((c: any) => typeof c === 'object' && c.sort);
          const asked = [...['search', 'filters', 'export'].filter((k) => props[k] !== undefined), ...(sorts ? ['sort'] : [])];
          for (const control of asked) out.push({ code: 'ui.query.no_control', params: { node: where, query: props.query, control } });
        }
        // A sortable column on a records list must be sortable in the blueprint (the server refuses the rest).
        const qc = records && props.query ? core.records?.[queries[props.query]?.entity] : undefined;
        if (qc) for (const col of props.columns ?? []) if (typeof col === 'object' && col.sort && !qc.list.sort.includes(fieldOf(col))) out.push({ code: 'ui.query.not_sortable', params: { query: props.query, field: fieldOf(col) } });
        // Every query reference anywhere in the props must exist (same deep walk as the access check).
        const walkQ = (v: any) => {
          if (typeof v === 'string') {
            if (/^q\.[a-z0-9_.]+$/.test(v) && !(v in queries)) out.push({ code: 'ui.ref.unknown_query', params: { node: where, query: v } });
          } else if (Array.isArray(v)) v.forEach(walkQ);
          else if (v && typeof v === 'object') Object.values(v).forEach(walkQ);
        };
        walkQ(props);
        if (props.entity) {
          // An entity is known from the core fixture or, on the records API, from its blueprint (never from the
          // tenant's own query lists, which could drift from what the server accepts).
          const ent = core.entities[props.entity] ?? (records ? core.records?.[props.entity]?.fields : undefined);
          const rc = records ? core.records?.[props.entity] : undefined;
          // A form running a blueprint command (not a plain create or update) lays out what the command takes: the
          // fields it sets and its declared inputs.
          const [cmdEntity, cmdName] = String(props.command ?? '').split('.');
          const cmd = rc && cmdEntity === props.entity ? rc.commands[cmdName] : undefined;
          const inputs = new Set(cmd?.inputs ?? []);
          if (!ent) out.push({ code: 'ui.ref.unknown_entity', params: { node: where, entity: props.entity } });
          else for (const g of props.layout ?? []) for (const fl of g.fields ?? []) if (!(fieldOf(fl) in ent) && !inputs.has(fieldOf(fl))) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: fieldOf(fl) } });
          // A time-of-day widget (G62) or a decimal one (G63) reads and writes an integer of minutes: on any other field it would send a
          // number the field does not hold. Only an int field of the entity takes it: a command input (loaded by
          // name, its type unknown here) is refused too.
          if (ent)
            for (const g of props.layout ?? [])
              for (const fl of g.fields ?? [])
                if (typeof fl === 'object' && INT_WIDGETS.includes(fl.widget) && ent[fieldOf(fl)]?.type !== 'int') out.push({ code: 'ui.form.widget_not_int', params: { node: where, field: fieldOf(fl), widget: fl.widget } });
          // Values from the route or the row (`values`, G26): every key is a field of the form, and on the records
          // API one its command writes (a laid-out field starts with it, any other is sent fixed with every write);
          // every value is a binding (the schema holds its shape) that must read something: `params.<name>` a
          // parameter the page declares, `row.<field>` a field the form's record query returns.
          for (const [k, v] of Object.entries<any>(props.values ?? {})) {
            if (ent && !(k in ent) && !inputs.has(k)) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: k } });
            // A list of options (G-PCA-1): only for a multi-select field (a json list of options), each one of them.
            if (Array.isArray(v)) {
              const fm = rc?.fields[k];
              if (fm && !(fm.type === 'json' && fm.options.length > 0)) out.push({ code: 'ui.form.value_list_not_multiple', params: { node: where, field: k } });
              else if (fm) for (const o of v) if (!fm.options.includes(o)) out.push({ code: 'ui.form.value_not_option', params: { node: where, field: k, value: String(o) } });
              continue;
            }
            const [root, name] = String(v).split('.');
            if (root === 'params' && !(page.params && Object.hasOwn(page.params, name))) out.push({ code: 'ui.form.value_unknown_param', params: { node: where, field: k, param: name } });
            if (root === 'row') {
              const rq = props.record?.query;
              if (typeof rq !== 'string') out.push({ code: 'ui.form.value_no_row', params: { node: where, field: k } });
              else if (queries[rq] && !(queries[rq].fields ?? []).includes(name)) out.push({ code: 'ui.ref.unknown_field', params: { node: where, field: `row.${name}` } });
            }
            // `<data>.<field>`: a field of the page's record
            if (name !== undefined && root !== 'params' && root !== 'row' && root !== REPEAT_ITEM) out.push(...recordField(where, root, name));
          }
          // Records forms follow the blueprint contract: a create sets only `create.fields`, an edit only
          // `update.fields`, a command form only the command's fields and inputs; every reference field is chosen
          // with the generic ref-picker, whose query searches the field's target entity and reads what the target's
          // display needs.
          out.push(...targetProblems(f, props, where, rc, cmd ? cmdName : undefined));
          if (rc) {
            const writable = cmd ? [...cmd.fields, ...cmd.inputs] : props.mode === 'create' ? rc.create : props.mode === 'edit' ? rc.update : null;
            for (const k of Object.keys(props.values ?? {}))
              if (rc.fields[k] && writable && !writable.includes(k)) out.push({ code: 'ui.form.field_not_writable', params: { node: where, field: k, mode: props.mode } });
            for (const g of props.layout ?? [])
              for (const fl of g.fields ?? []) {
                const name = fieldOf(fl);
                const fm = rc.fields[name];
                if (!fm) continue;
                // the server decides when this field shows (ADR 033): a second condition here could only disagree with it
                if (typeof fl === 'object' && fl.show_if !== undefined && rc.ruled.includes(name)) out.push({ code: 'ui.form.show_if_on_ruled_field', params: { node: where, field: name } });
                if (writable && !writable.includes(name)) out.push({ code: 'ui.form.field_not_writable', params: { node: where, field: name, mode: props.mode } });
                const picker = typeof fl === 'object' ? fl.picker : undefined;
                if (fm.ref && !picker && props.mode !== 'filter') out.push({ code: 'ui.form.ref_needs_picker', params: { node: where, field: name } });
                if (!picker) continue;
                // A people picker (G16): a uuid person field with no ref picks from a directory query and sends the
                // person's link field (`send`), which the query returns and never leaves empty.
                if (!fm.ref && fm.type === 'uuid' && picker.send !== undefined) {
                  const dq = queries[picker.query];
                  if (!(DIRECTORY_LINK_FIELDS as readonly string[]).includes(picker.send)) out.push({ code: 'ui.form.picker_bad_send', params: { node: where, field: name, send: String(picker.send) } });
                  if (picker.create) out.push({ code: 'ui.form.picker_bad_create', params: { node: where, field: name } }); // nobody is added to the directory from a form
                  if (!dq) continue; // reported as an unknown query
                  if (dq.kind !== 'directory') {
                    out.push({ code: 'ui.form.picker_wrong_query', params: { node: where, field: name, query: picker.query, entity: String(dq.entity) } });
                    continue;
                  }
                  for (const need of ['id', 'display_name', String(picker.send)])
                    if (!(dq.fields ?? []).includes(need)) out.push({ code: 'ui.form.picker_missing_field', params: { node: where, query: picker.query, field: need } });
                  if (dq.args?.[`is_not_empty.${picker.send}`] !== 'true') out.push({ code: 'ui.form.picker_send_may_be_empty', params: { node: where, query: picker.query, field: String(picker.send) } });
                  continue;
                }
                if (!fm.ref) {
                  out.push({ code: 'ui.form.picker_not_a_ref', params: { node: where, field: name } });
                  continue;
                }
                // a list of references (`refs`) is chosen several at a time, a single reference one at a time
                if (!!picker.multiple !== !!fm.list) out.push({ code: 'ui.form.picker_multiple', params: { node: where, field: name } });
                // a reference picker sends the target record's id: it declares no other field to send
                if (picker.send !== undefined) out.push({ code: 'ui.form.picker_bad_send', params: { node: where, field: name, send: String(picker.send) } });
                const pq = queries[picker.query];
                if (!pq) continue; // reported as an unknown query
                const tc = core.records?.[fm.ref];
                if (pq.entity !== fm.ref || (pq.kind ?? 'list') !== 'list') {
                  out.push({ code: 'ui.form.picker_wrong_query', params: { node: where, field: name, query: picker.query, entity: fm.ref } });
                  continue;
                }
                if (picker.create) {
                  const to = tc?.fields?.[picker.create.field];
                  if (picker.multiple || picker.create.command !== `${fm.ref}.create` || to?.type !== 'text' || !tc?.create?.includes(picker.create.field)) out.push({ code: 'ui.form.picker_bad_create', params: { node: where, field: name } });
                }
                if (!tc?.list.search.length) out.push({ code: 'ui.query.no_search', params: { query: picker.query, entity: fm.ref } });
                for (const need of ['id', ...(tc?.display ?? [])])
                  if (!(pq.fields ?? []).includes(need)) out.push({ code: 'ui.form.picker_missing_field', params: { node: where, query: picker.query, field: need } });
              }
          }
          for (const g of props.layout ?? []) for (const fl of g.fields ?? []) if (typeof fl === 'object') cel(where, fl.show_if);
        }
        if (props.threshold) (cel(where, props.threshold.warn), cel(where, props.threshold.danger));
        // actions inside props: refs and labels were checked by the walk above; links and rules here
        for (const a of [props.row_action, ...(props.row_actions ?? []), props.empty?.action, props.route]) {
          if (!a) continue;
          links(where, a);
          cel(where, a.show_if);
          // G-PCB-16: an icon-only link is named by its label (a command or a call has a default one; a route none)
          if (a.route && a.icon && !a.label) out.push({ code: 'ui.action.icon_needs_label', params: { node: where, route: a.route } });
        }
        // responsive: two-dimensional blocks need a compact variant (WCAG 1.4.10 exception must be declared)
        if (core.blocks[blockRef]?.two_dimensional) {
          const hiddenCompact = n.at?.compact?.hidden === true;
          const ok =
            hiddenCompact ||
            (blockRef.startsWith('table') && (props.collapse === 'cards' || (props.columns ?? []).length <= 3)) ||
            (blockRef.startsWith('calendar') && (cascade<string[]>(props.views, 'compact') ?? []).every((v) => v === 'agenda' || v === 'day')) ||
            (blockRef.startsWith('map') && !!n.fallback);
          if (!ok) out.push({ code: 'ui.responsive.no_compact_variant', params: { node: where, block: blockRef } });
        }
      };
      check(n.block, n.props, n.id);
      if (n.fallback) check(n.fallback.block, n.fallback.props, `${n.id}.fallback`);
      // node actions: refs and labels were checked with the page walk; links and rules here
      for (const a of n.actions ?? []) (links(n.id, a), cel(n.id, a.show_if));
    });
    // a tile compares with the period before only under a `timeframe@1` (f-stats-period)
    for (const [id, n] of blocksById) if (n.props?.compare !== undefined && !timeframeTargets.has(id)) out.push({ code: 'ui.tile.compare_without_period', params: { node: id } });
    // One of the pack's figures is one row of numbers: a tile reads it, nothing else can draw it.
    const figureReads = (x: any): void => {
      if (!x || typeof x !== 'object') return;
      if (Array.isArray(x)) return x.forEach(figureReads);
      const tile = typeof x.block === 'string' && x.block.startsWith('tile@');
      for (const [k, y] of Object.entries<any>(x)) {
        if (tile && k === 'props' && y && typeof y === 'object') figureReads({ ...y, query: undefined, source: undefined });
        else if (typeof y === 'string' && (k === 'query' || k === 'source')) {
          const id = k === 'query' ? y : page.data?.[y]?.query;
          if (queries[id]?.kind === 'metric') out.push({ code: 'ui.query.wrong_kind', params: { node: String(x.id ?? pid), query: String(id), kind: 'metric' } });
        } else figureReads(y);
      }
    };
    figureReads(page.layout);
    // G-PCL-33: a series' `fields` names only fields a control of its chart sends; another key is a typo that would
    // silently filter nothing
    for (const [id, n] of blocksById)
      if (String(n.block).startsWith('chart@'))
        ((n.props?.counts ?? []) as any[]).forEach((s, i) => {
          for (const k of Object.keys(s?.fields ?? {}))
            if (!chartControlFields.get(id)?.has(k)) out.push({ code: 'ui.filter.series_field_unknown', params: { node: id, count: String(i), field: k } });
        });
    if (maxDepth > LIMITS.depth) out.push({ code: 'ui.limit.depth', params: { page: pid, depth: String(maxDepth), max: String(LIMITS.depth) } });
    if (blocks > LIMITS.blocks) out.push({ code: 'ui.limit.blocks', params: { page: pid, count: String(blocks), max: String(LIMITS.blocks) } });
  }
  if (out.some((e) => e.code.startsWith('ui.schema') || e.code.startsWith('ui.ref') || e.code.startsWith('ui.override'))) return out;

  if (out.some((e) => e.code === 'ui.cel.client_root_not_allowed')) return out;

  // compiled checks. Coverage: every size class, union of roles, full client. Document size: the worst
  // case over every role set (and the union), size class, client build and locale; the union is not an
  // upper bound on its own, because screen variants select a different page per role set.
  const reachable: Reachable = new Map();
  const allRoles = f.tenant.roles;
  const fullClient = core.clients[0];
  for (const pid of Object.keys(b.pages)) {
    for (const sc of SIZE_CLASSES) {
      const { doc } = compileScreen(b, { roles: allRoles, size: sc, client: fullClient, locale: f.tenant.locales[0], route: pid }, { reachable });
      if (doc.kind === 'screen' && countBlocks(doc.root) === 0) out.push({ code: 'ui.responsive.empty_at', params: { page: pid, size_class: sc } });
    }
  }
  const roleSets = [...(f.tenant.role_sets ?? []), allRoles];
  const routesAll = [...new Set([...Object.keys(b.pages), ...Object.keys(f.screens.routes ?? {})])];
  for (const route of routesAll) {
    let worst = { gz: 0, where: '' };
    for (const roles of roleSets)
      for (const client of core.clients)
        for (const locale of f.tenant.locales)
          for (const sc of SIZE_CLASSES) {
            const { doc } = compileScreen(b, { roles, size: sc, client, locale, route }, { reachable });
            if (doc.kind !== 'screen') continue;
            const gz = docSize(doc).gz;
            if (gz > worst.gz) worst = { gz, where: `${[...roles].sort().join('+')}/${client.id}/${locale}/${sc}` };
          }
    if (worst.gz > LIMITS.doc_gz_bytes)
      out.push({ code: 'ui.limit.document_size', params: { page: route, gz_bytes: String(worst.gz), max: String(LIMITS.doc_gz_bytes), worst_case: worst.where } });
  }
  // Navigation is limited the way a person sees the menu: per declared role set and size class, after pruning (the
  // file may hold up to 40 items for many role sets). A list of entries (a rail or sidebar, or the "More" list behind
  // bottom tabs): 12 top-level entries, a group counting as one, and 12 items inside any one group. The tab bar itself:
  // 7 visible entries, "More" included.
  const full = core.clients.reduce((a, c) => (c.blocks.length >= a.blocks.length ? c : a), core.clients[0]);
  // every declared role set: the combinations people hold (G31). Roles that no declared set holds together are never
  // one menu, so two disjoint role sets each get their own limit; a tenant that declares no set counts all its roles.
  const navSets = f.tenant.role_sets?.length ? f.tenant.role_sets : [f.tenant.roles];
  for (const roles of navSets)
    for (const sc of SIZE_CLASSES) {
      const n = new Compiler(b, { roles, size: sc, client: full, locale: f.tenant.locales[0] }, { reachable }).nav();
      const at = { roles: [...roles].sort().join('+'), size_class: sc, pattern: n.pattern };
      const groups = new Set(n.groups.map((g) => g.id));
      const list = (entries: { group?: string }[], where: string) => {
        const inGroup = (i: { group?: string }) => !!i.group && groups.has(i.group);
        const top = entries.filter((i) => !inGroup(i)).length + new Set(entries.filter(inGroup).map((i) => i.group)).size;
        if (top > LIMITS.nav_side_items) out.push({ code: 'ui.limit.nav_items', params: { ...at, list: where, count: String(top), max: String(LIMITS.nav_side_items) } });
        for (const g of groups) {
          const k = entries.filter((i) => i.group === g).length;
          if (k > LIMITS.nav_group_items) out.push({ code: 'ui.limit.nav_group_items', params: { ...at, list: where, group: g, count: String(k), max: String(LIMITS.nav_group_items) } });
        }
      };
      // the tab bar itself never holds more than four tabs and "More" (the compiler's split), so the overflow behind
      // "More" is the list that can grow
      if (n.pattern === 'bottom-tabs') list(n.more, 'more');
      else list([...n.items, ...n.more], 'main');
    }
  return out;
}

/** A value as text with its object keys sorted, so two equal declarations give the same text. */
function stable(v: unknown): string {
  if (Array.isArray(v)) return `[${v.map(stable).join(',')}]`;
  if (v && typeof v === 'object') return `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${stable((v as any)[k])}`).join(',')}}`;
  return JSON.stringify(v) ?? 'null';
}

/** The read a picker, a command input or a source makes: its declared query with its args (none and `{}` alike). */
function readKey(query: string, args: unknown): string {
  const a = args && typeof args === 'object' && Object.keys(args).length ? stable(args) : '';
  return `pick|${query}|${a}`;
}

/** The read a folded block makes: its declared query with everything else it declares beside it (args, `filter_from`,
 *  a calendar layer's `choose`, ...), its id and empty entries aside, so only an identical declaration is the same read. */
function blockReadKey(query: string, x: Record<string, unknown>): string {
  const empty = (v: unknown) => v === undefined || v === null || (typeof v === 'object' && !Array.isArray(v) && !Object.keys(v as object).length);
  const rest = Object.fromEntries(Object.entries(x).filter(([k, v]) => k !== 'id' && !empty(v)));
  return `block|${query}|${stable(rest)}`;
}

/** The kinds of query that answer one row of figures: a count, or a figure the pack declares. */
const FIGURE_KINDS: ReadonlySet<unknown> = new Set(['count', 'metric']);
/** The measures that divide one figure by another: they come with their `part` and `whole`. */
const DIVIDES: ReadonlySet<string> = new Set(['share', 'ratio']);
/** Those that say how many records they are taken over. */
const MEANS: ReadonlySet<string> = new Set(['average', 'median']);
/** What narrows a figure (GET /v1/metrics/{entity}/{id}): the list's filters, its search, whose records. */
const metricArg = (k: string) => k.startsWith('f.') || ['q', 'filter', 'self', 'audience', 'audience_mode'].includes(k);

/** The list a one-load block (a chart) reads in its load besides its counts: its category names, by the same declared
 *  query with no args as a picker over that list. Its series are counts (`/count`), another read than a list. */
function oneLoadReads(props: any): string[] {
  return typeof props?.categories?.query === 'string' ? [readKey(props.categories.query, undefined)] : [];
}

/**
 * A page's query budget (moved out of validateBundle for the tests, G64): page data entries plus every block-level
 * query anywhere in the tree, fallbacks included, each counted where it sits, so the one tab of filter-preset tabs is
 * counted once whatever the number of presets (a preset is a filter, not a query). Queries that run only on a user's
 * interaction (a ref-picker's search, a command's input) do not load with the page: they have their own budget. So do
 * a route form's `sources` when the form sits in a drawer (its pickers' rows, read when the user opens the drawer),
 * counted once per query: the forms of one dialog (a session, a series) pick from the same lists. A form on the page
 * itself reads its sources with the page: they count there, once per query too. The queries of a region folded at
 * first (`collapsible.collapsed`, G27) are lazy as well: they run when the user opens it. A query that several pickers
 * or inputs name (a ref-picker's search, a command's input) counts once too (G-PCC-LAZY-PICKERS): it is one list the
 * reader searches, whichever field asks; two different queries still count two. More generally the lazy budget counts
 * each distinct declared read once (G-PCL-32): pickers, inputs and drawer sources by query and args; a folded block by
 * its query and everything it declares beside it, so two folded tables narrowed by different `filter_from` count two;
 * and a picker over the list a folded chart names its categories from (same declared query, no args) is not counted
 * again. A tile's own count or figure (G-PCW-11) is one row, not a list: those that load with the page have a budget of
 * their own, so a dashboard of figures keeps its lists. A folded filter panel's `ref` field, or `chips` over a reference, reads its options list as a picker does
 * (orch #171). A comparing tile's previous period and each chart still count on their own; the limit itself is unchanged.
 */
export function pageQueries(page: any, figureQueries?: ReadonlySet<string>): { page: number; lazy: number; figures?: number } {
  let figures = 0;
  let queryRefs = Object.keys(page.data ?? {}).length;
  let lazyRefs = 0;
  const pageSources = new Set<string>();
  // the lazy reads, by query and args (`readKey`): each distinct one counts once; `chartReads` what folded one-load
  // blocks read already, counted with their block
  const lazyReads = new Set<string>();
  const chartReads = new Set<string>();
  const LAZY = new Set(['picker', 'input']);
  const FILTER_PANEL_LISTS = new Set(['ref', 'chips']);
  // a budget, not access: counted by key (free-key maps skipped)
  const FREE = new Set<string>(REF_FREE_KEYS);
  const countQueries = (x: any, lazy: boolean, drawer: boolean, picker = false, panel = false): void => {
    if (Array.isArray(x)) return x.forEach((y) => countQueries(y, lazy, drawer, picker, panel));
    if (!x || typeof x !== 'object') return;
    const inDrawer = drawer || (x.type === 'region' && !!x.drawer);
    // a region folded at first (G27) draws its children, and runs their queries, only once the user opens it
    const folded = lazy || (x.type === 'region' && x.collapsible?.collapsed === true);
    // a block that loads as one (ONE_LOAD_BLOCKS, G-PCA2-8) is one query of the budget: a chart sends at most
    // CHART_MAX_SERIES (8) series counts plus one read of its category names, so one chart is up to 9 reads in one load
    if (x.type === 'block' && typeof x.block === 'string' && ONE_LOAD_BLOCKS.has(x.block)) {
      if (folded) oneLoadReads(x.props).forEach((k) => chartReads.add(k));
      return void (folded ? lazyRefs++ : queryRefs++);
    }
    // props of a tile that reads its own figure (twice when it compares), loaded with the page
    if (x.type === 'block' && !folded && String(x.block).startsWith('tile@') && figureQueries?.has(x.props?.query)) {
      figures += x.props.compare === 'previous' ? 2 : 1;
      return x.fallback && countQueries(x.fallback, folded, inDrawer, picker, panel);
    }
    for (const [k, y] of Object.entries(x)) {
      if (FREE.has(k)) continue;
      // a tile that compares (f-stats-period) reads its count twice: this period and the one before (one more here)
      const before = k === 'query' && typeof y === 'string' && !picker && x.compare === 'previous';
      if (before) folded ? lazyRefs++ : queryRefs++;
      if (k === 'sources' && y && typeof y === 'object') Object.values<any>(y).forEach((src) => typeof src?.query === 'string' && (inDrawer || folded ? lazyReads.add(readKey(src.query, src.args)) : pageSources.add(src.query)));
      // a folded filter panel's field that lists its options by a query (a `ref` field, `chips` over a reference) reads that
      // list as a picker does, with no args: the same read as a picker over it or a folded chart's category names
      else if (k === 'query' && typeof y === 'string') picker || (folded && panel && FILTER_PANEL_LISTS.has(x.kind)) ? lazyReads.add(readKey(y, x.args)) : folded ? lazyReads.add(blockReadKey(y, x)) : queryRefs++;
      else countQueries(y, folded || LAZY.has(k), inDrawer, picker || LAZY.has(k), panel || (x.type === 'block' && typeof x.block === 'string' && x.block.startsWith('filter-panel@')));
    }
  };
  countQueries(page.layout, false, false);
  lazyRefs += [...lazyReads].filter((k) => !chartReads.has(k)).length;
  queryRefs += pageSources.size;
  return figureQueries ? { page: queryRefs, lazy: lazyRefs, figures } : { page: queryRefs, lazy: lazyRefs };
}

/**
 * k-query-context-args: the shell's context a binding or an expression reads, string literals aside: for each read,
 * the path after `context` as written (`.mode`, `.modeType`, `['mode']`, '' for `context` alone). Only `.mode`, the
 * key exactly, is a read the host serves.
 */
export function contextReads(v: string): string[] {
  const code = v.replace(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'/g, '""');
  return [...code.matchAll(new RegExp(`(?<![\\w.$])${CONTEXT_ROOT}(?![\\w$])((?:\\s*(?:\\.\\s*[A-Za-z_$][\\w$]*|\\[[^\\]]*\\]))*)`, 'g'))].map((m) => m[1].replace(/\s+/g, ''));
}

/**
 * k-query-context-args: the problems of a page's arguments that read the shell's context (`context.<key>`), wherever
 * an `args` map sits (page data, blocks, sources, actions), as a bare path or inside an expression:
 * - only `context.<a key the context has>`, exactly (`ui.binding.unknown_context`: `context.modeType`, `context.Mode`,
 *   `context.mode.id`, `context` alone and `context['mode']` would read nothing, or bypass this check);
 * - `context.mode` only with a shell mode switch whose every option has an id (`ui.binding.no_mode_context`): without
 *   one the mode is always empty;
 * - `audience_mode`, read or fixed, only with `audience` beside it, in the args or the query's own: the server refuses
 *   one without the other (`ui.query.mode_needs_audience`).
 * Until a mode is current (a new tab, a link to a page of no mode, a role whose switch is pruned), `context.mode` is
 * empty, an empty value is not sent, and the list holds every mode the reader may read.
 */
export function contextArgs(pid: string, page: any, nav: any, queries: Record<string, any> = {}): ReasonCode[] {
  const out: ReasonCode[] = [];
  const options: any[] = Array.isArray(nav?.mode_switch?.options) ? nav.mode_switch.options : [];
  const modes = options.length >= 2 && options.every((o) => typeof o?.id === 'string');
  const keys = new Set((CONTEXT_KEYS as readonly string[]).map((k) => `.${k}`));
  const read = (v: unknown) => {
    if (typeof v !== 'string') return;
    for (const path of contextReads(v)) {
      if (!keys.has(path)) out.push({ code: 'ui.binding.unknown_context', params: { page: pid, key: path || CONTEXT_ROOT } });
      else if (path === '.mode' && !modes) out.push({ code: 'ui.binding.no_mode_context', params: { page: pid } });
    }
  };
  const visit = (x: any): void => {
    if (Array.isArray(x)) return x.forEach(visit);
    if (!x || typeof x !== 'object') return;
    const args = x.args && typeof x.args === 'object' && !Array.isArray(x.args) ? x.args : null;
    if (args && typeof x.query === 'string') {
      const all = { ...(queries[x.query]?.args ?? {}), ...args };
      if (all.audience_mode !== undefined && all.audience === undefined) out.push({ code: 'ui.query.mode_needs_audience', params: { page: pid, query: x.query } });
    }
    for (const [k, y] of Object.entries(x)) {
      if (k === 'args' && args) Object.values(args).forEach(read);
      else visit(y);
    }
  };
  visit(page);
  return out;
}

