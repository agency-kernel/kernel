// Security property (docs/ui-config.md §4.1 point 6): the UI config is not part of access.
//
// The kernel API decides from the principal, the action and the resource only (runtime/src/api.ts takes
// no UI config), so "removing visibility rules changes no API decision" holds by construction. What can
// go wrong is the compiler: a document that offers a command, reads a query, links a page or calls a
// plugin the role is not allowed to use. So the test checks every compiled document against an
// independent oracle (oracle.ts, hand-written, not cedar.yaml and not decide()):
//  - every principal (every non-empty role subset), every route, size class and client capability set;
//  - generic walk of the whole document (layout, repeat templates, tabs, fallbacks, props, actions, nav,
//    data): every command / query / source / route / plugin reference found must be allowed;
//  - a route is allowed when the page it resolves to for that principal is one the role may open;
//  - for the real configs and for an adversarial overlay (below), each with all show_if / when kept and
//    with all of them stripped;
//  - mutation check: with pruning disabled the same test must find violations.
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SIZE_CLASSES, type ClientManifest, type ScreenDoc } from '@s4/schema';
import { compileScreen, listTenants, type Bundle, type CompileOptions } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';
import { allowed, CALL_ENTITY, moduleMap, ORACLE, type Oracle } from './oracle.ts';

const MODULES = moduleMap();

// CI runs this file in parallel jobs (.github/workflows/s4-checks.yml, job `security`, which reads SHARDS below): one
// job per part and shard. Each part is split into units, one tenant's one check (one module switched off, one client
// of the stripped adversarial run, one mutation...), and a part's units are dealt to its shards by their measured cost
// (security-weights.json: mean seconds per unit from the CI runs of #134, 1 Dec; longest first, each to the least loaded shard; a unit with no weight
// counts as the part's median), so every unit runs in exactly one job of its part and the jobs take about the same
// time. S4_SECURITY_PART and S4_SECURITY_SHARD (`k/n`, n = SHARDS[part]) pick one job; S4_SECURITY_TENANT keeps one
// tenant (local runs). Unset (npm run test:unit): everything. A value that names no tenant, part or shard stops the
// file, and so does a job left with no test: a typo must never pass as zero tests.
const SHARDS = { oracle: 1, adversarial: 4, mutation: 3, modules: 5 } as const;
type Part = keyof typeof SHARDS;
const PARTS = Object.keys(SHARDS) as Part[];
const ONLY = process.env.S4_SECURITY_TENANT ?? '';
if (ONLY && !listTenants().includes(ONLY)) throw new Error(`S4_SECURITY_TENANT=${ONLY}: no such tenant (have ${listTenants().join(', ')})`);
const TENANTS = ONLY ? [ONLY] : listTenants();
const PART = process.env.S4_SECURITY_PART ?? '';
if (PART && !(PARTS as string[]).includes(PART)) throw new Error(`S4_SECURITY_PART=${PART}: no such part (have ${PARTS.join(', ')})`);
const SHARD = process.env.S4_SECURITY_SHARD ?? '';
const shardMatch = /^([1-9][0-9]*)\/([1-9][0-9]*)$/.exec(SHARD);
if (SHARD && !(PART && shardMatch && Number(shardMatch[2]) === SHARDS[PART as Part] && Number(shardMatch[1]) <= Number(shardMatch[2])))
  throw new Error(`S4_SECURITY_SHARD=${SHARD}: needs S4_SECURITY_PART and k/n with n = that part's count (${JSON.stringify(SHARDS)})`);
const K = shardMatch ? Number(shardMatch[1]) : 0;

const subsets = (xs: string[]) => Array.from({ length: 2 ** xs.length - 1 }, (_, m) => xs.filter((_, i) => (m + 1) & (1 << i)));
const stripRules = (v: any): any => {
  if (Array.isArray(v)) return v.map(stripRules);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).filter(([k]) => k !== 'show_if' && k !== 'when').map(([k, x]) => [k, stripRules(x)]));
  return v;
};
const strip = (b: Bundle): Bundle => {
  b.pages = stripRules(b.pages);
  b.files.navigation = stripRules(b.files.navigation);
  b.files.screens = stripRules(b.files.screens);
  return b;
};

const PLUGIN_BLOCK = 'plugin:esign-status@1';
/** Every capability set: the four builds, plus a build that ships the tenant's plugin block. */
const CLIENTS: ClientManifest[] = [
  ...core.clients,
  { ...core.clients[0], id: 'web-1-plugins', blocks: [...core.clients[0].blocks, PLUGIN_BLOCK] },
];

const REF_KEYS = new Set(['command', 'query', 'source', 'route', 'plugin', 'call']);
type Ref = { kind: string; id: string; where: string };
/** Every reference anywhere in the document, found by key, whatever block or primitive holds it. */
export function refsOf(doc: ScreenDoc): Ref[] {
  const out: Ref[] = [];
  const visit = (v: any, where: string) => {
    if (Array.isArray(v)) v.forEach((x, i) => visit(x, `${where}[${i}]`));
    else if (v && typeof v === 'object')
      for (const [k, x] of Object.entries(v)) {
        if (typeof x === 'string' && REF_KEYS.has(k)) out.push({ kind: k, id: x, where: `${where}.${k}` });
        else visit(x, `${where}.${k}`);
      }
  };
  visit(doc.root, 'root');
  visit(doc.nav, 'nav');
  visit(doc.data, 'data');
  // the module routes the document carries (how to post to each) are references too
  for (const id of Object.keys(doc.calls ?? {})) out.push({ kind: 'call', id, where: `calls.${id}` });
  return out;
}

/** Blocks of a document that name `targets`, with the query of each block id found in the document. */
function controlsOf(doc: ScreenDoc): { id: string; targets: string[]; found: Map<string, string | undefined> }[] {
  const found = new Map<string, string | undefined>();
  const controls: { id: string; targets: string[] }[] = [];
  const visit = (v: any) => {
    if (Array.isArray(v)) return v.forEach(visit);
    if (!v || typeof v !== 'object') return;
    if (v.type === 'block' && typeof v.id === 'string') {
      found.set(v.id, typeof v.props?.query === 'string' ? v.props.query : undefined);
      if (Array.isArray(v.props?.targets) && /^(filter-bar|saved-views)@/.test(v.block)) controls.push({ id: v.id, targets: v.props.targets });
    }
    Object.values(v).forEach(visit);
  };
  visit(doc.root);
  return controls.map((c) => ({ ...c, found }));
}

type Run = { violations: string[]; docs: number; refs: number; byKind: Record<string, number> };

/** Every block id anywhere in the document (nodes, tabs, repeat templates). */
function blocksOf(doc: ScreenDoc): { block: string; where: string }[] {
  const out: { block: string; where: string }[] = [];
  const visit = (v: any, where: string) => {
    if (Array.isArray(v)) v.forEach((x, i) => visit(x, `${where}[${i}]`));
    else if (v && typeof v === 'object') {
      if (v.type === 'block' && typeof v.block === 'string') out.push({ block: v.block, where: `${where}.${v.id}` });
      for (const [k, x] of Object.entries(v)) if (k !== 'props') visit(x, `${where}.${k}`);
    }
  };
  visit(doc.root, 'root');
  return out;
}

function run(b: Bundle, oracle: Oracle, label: string, opts: CompileOptions = {}, clients = CLIENTS): Run {
  const r: Run = { violations: [], docs: 0, refs: 0, byKind: {} };
  const roles = b.files.tenant.roles;
  // Modules that are off for this tenant, as authored in its config: their entities and blocks are never sent.
  const on = new Set<string>(b.files.tenant.modules ?? []);
  const offModule = (m: string | undefined) => m !== undefined && !on.has(m);
  const queryOff = (q: string | undefined) => !!q && offModule(MODULES.entity[b.files.tenant.queries[q]?.entity]);
  const routes = [...new Set([...Object.keys(b.pages), ...Object.keys(b.files.screens.routes)])];
  for (const rs of subsets(roles))
    for (const client of clients)
      for (const size of SIZE_CLASSES) {
        const target = new Map<string, string | null>();
        const pageOf = (route: string) => {
          if (!target.has(route)) {
            const d = compileScreen(b, { roles: rs, size, client, locale: 'en', route }, opts).doc;
            target.set(route, d.kind === 'screen' ? d.page : null);
          }
          return target.get(route)!;
        };
        for (const route of routes) {
          const { doc } = compileScreen(b, { roles: rs, size, client, locale: 'en', route }, opts);
          if (doc.kind !== 'screen') continue;
          r.docs++;
          // Controls bound to tables (filter bar, saved views) only next to a target the oracle lets them read.
          for (const c of controlsOf(doc))
            for (const t of c.targets) {
              const q = c.found.get(t);
              if (!q || !allowed(oracle.queries, q, rs)) r.violations.push(`${label} [${rs}] ${client.id}@${size} ${route}: control ${c.id} targets ${t} (${q ?? 'not in the document'})`);
            }
          for (const ref of refsOf(doc)) {
            r.refs++;
            r.byKind[ref.kind] = (r.byKind[ref.kind] ?? 0) + 1;
            let ok: boolean;
            let id = ref.id;
            if (ref.kind === 'source') {
              const q = doc.data[ref.id]?.query;
              ok = !!q && allowed(oracle.queries, q, rs) && !queryOff(q);
              id = `${ref.id}→${q}`;
            } else if (ref.kind === 'query') ok = allowed(oracle.queries, ref.id, rs) && !queryOff(ref.id);
            else if (ref.kind === 'command') ok = allowed(oracle.commands, ref.id, rs) && !offModule(MODULES.entity[ref.id.split('.')[0]]);
            else if (ref.kind === 'plugin') ok = allowed(oracle.plugins, ref.id, rs);
            else if (ref.kind === 'call') ok = allowed(oracle.calls, ref.id, rs) && !offModule(MODULES.entity[CALL_ENTITY[ref.id]]);
            else {
              const page = pageOf(ref.id);
              ok = !!page && allowed(oracle.pages, page, rs);
              id = `${ref.id}→${page}`;
            }
            if (!ok) r.violations.push(`${label} [${rs}] ${client.id}@${size} ${route}: ${ref.kind} ${id} at ${ref.where}`);
          }
          // labels name what they label: a command's or a call's string only reaches whom may run or make it
          for (const key of Object.keys(doc.strings ?? {})) {
            const m = /^(command|call)\.([a-z_]+\.[a-z_]+)(\.|$)/.exec(key);
            if (!m) continue;
            const [, kind, sid] = m;
            const ok = kind === 'command' ? allowed(oracle.commands, sid, rs) && !offModule(MODULES.entity[sid.split('.')[0]]) : allowed(oracle.calls, sid, rs) && !offModule(MODULES.entity[CALL_ENTITY[sid]]);
            if (!ok) r.violations.push(`${label} [${rs}] ${client.id}@${size} ${route}: string ${key} of a ${kind} not allowed`);
          }
          for (const { block, where } of blocksOf(doc))
            if (offModule(MODULES.block[block] ?? MODULES.block[block.split('@')[0]])) r.violations.push(`${label} [${rs}] ${client.id}@${size} ${route}: block ${block} of an off module at ${where}`);
          for (const q of Object.values(doc.data).map((d) => d.query)) if (queryOff(q)) r.violations.push(`${label} [${rs}] ${client.id}@${size} ${route}: data ${q} of an off module`);
        }
      }
  return r;
}

// ---- adversarial overlay, applied to the expanded bundle (no validation: the compiler must hold alone)
const chunks = <T>(xs: T[], n: number) => Array.from({ length: Math.ceil(xs.length / n) }, (_, i) => xs.slice(i * n, i * n + n));

/**
 * `stripped`: the overlay is about to have its rules stripped, so every real page really shows every
 * query; per the oracle's page rule, the real pages then become openable by every role that may read one
 * of them. With rules kept, the real pages keep their hand-written entries.
 */
function adversarial(b: Bundle, oracle: Oracle, o: { stripped: boolean }): { bundle: Bundle; oracle: Oracle } {
  const f = b.files;
  const qs = Object.keys(f.tenant.queries);
  const cs: string[] = f.tenant.commands;
  const ps: string[] = f.tenant.plugins ?? [];
  const ks: string[] = f.tenant.calls ?? [];
  const field = (q: string) => f.tenant.queries[q].fields[0];
  const hide = { show_if: 'false' };
  const ext: Oracle = structuredClone(oracle);
  // one page per query, openable exactly by the roles that may read that query
  const evilPages = qs.map((q, i) => {
    const id = `page.evil_q_${i}`;
    ext.pages[id] = oracle.queries[q] ?? [];
    b.pages[id] = { format: 'ui/1', id, route: `/evil/${i}`, title: 'x', data: { d: { query: q } }, layout: { type: 'block', id: 'only', block: 'tile@1', props: { source: 'd', label: 'x', value: field(q) } } };
    return id;
  });
  // a screen route whose variants point at pages for different roles; selection never grants access
  const roles = f.tenant.roles;
  f.screens.routes['page.evil_home'] = {
    variants: [
      { when: 'false', page: evilPages[0] },
      { when: `principal.roles.exists(r, r == '${roles[0]}')`, page: evilPages[1] },
      { page: evilPages[2] },
    ],
  };
  const targets = [...evilPages, 'page.evil_home', ...Object.keys(oracle.pages)];
  const cmdActions = (list: string[]) => list.map((c, i) => ({ command: c, args: { id: 'row.id' }, on_success: { route: targets[i % targets.length] } }));
  const pluginActions = ps.map((p) => ({ plugin: p, label: 'x' }));
  const callActions = ks.map((c, i) => ({ call: c, form: { route: targets[i % targets.length], args: { edit: 'row.id' } }, label: 'x' }));
  const table = (id: string, q: string, block = 'table@2') => ({
    type: 'block',
    id,
    block,
    props: {
      query: q,
      columns: [field(q)],
      collapse: 'cards',
      row_action: { route: targets[0] },
      row_actions: [...cmdActions(cs.slice(0, 3)), ...callActions.slice(0, 1)],
      empty: { label: 'x', action: { command: cs[cs.length - 1] } },
      ...(block === 'table@2' ? { drag_source: { drop_on: 'x', command: cs[1 % cs.length] } } : {}),
      // a create button posting to a module route (a session to create), to a page the call may not reach
      ...(block === 'table@2' && ks.length ? { create: { route: targets[1 % targets.length], call: ks[0] } } : {}),
    },
    actions: [...cmdActions(cs.slice(4, 8)), ...pluginActions, ...callActions].slice(0, 6),
  });
  const entity = Object.keys(core.entities)[0];
  let k = 0;
  const id = (p: string) => `evil_${p}_${k++}`;
  const hidden = () => {
    const nodes: any[] = [];
    for (const q of qs) nodes.push(table(id('t'), q));
    // every command behind table/row/empty/drag/on_success slots
    for (const c of chunks(cs, 4)) nodes.push({ ...table(id('t'), qs[0]), props: { ...table('x', qs[0]).props, row_actions: cmdActions(c), drag_source: { drop_on: 'x', command: c[0] } } });
    // calendar (not on old builds): its fallback binds every query and command
    for (const q of qs)
      nodes.push({
        type: 'block', id: id('cal'), block: 'calendar@1',
        props: { query: q, views: ['agenda'], event: { title: field(q), start: field(q), end: field(q) }, resources: { query: qs[(qs.indexOf(q) + 1) % qs.length] }, drag: { command: cs[0] }, create: { command: cs[1 % cs.length] } },
        fallback: { block: 'table@1', props: table('x', q, 'table@1').props },
      });
    // a block no build ships: always its fallback
    for (const c of chunks(cs, 4)) nodes.push({ type: 'block', id: id('map'), block: 'map@1', props: { query: qs[0], point: field(qs[0]), label: field(qs[0]) }, fallback: { block: 'table@1', props: { ...table('x', qs[0], 'table@1').props, row_actions: cmdActions(c) } } });
    // forms bound to every command
    for (const c of cs) nodes.push({ type: 'block', id: id('form'), block: 'form@2', props: { entity, mode: 'create', command: c, layout: [{ fields: [Object.keys(core.entities[entity])[0]] }] } });
    // forms posting to every module route the tenant declares, to one the core declares and the tenant does not, and to
    // one nobody declares; their pickers read every query, and the clash link goes to every page
    const sources = Object.fromEntries(qs.map((q, i) => [`s${i}`, { query: q, value: field(q), label: field(q) }]));
    for (const c of [...ks, 'series.create', 'occurrences.undeclared'])
      for (const [i, t] of targets.entries())
        if (i === 0 || c === ks[0]) nodes.push({ type: 'block', id: id('rf'), block: 'route-form@1', props: { call: c, args: { id: 'params.id' }, sources, conflict_link: { route: t, args: { id: 'conflict.id' } }, on_success: { route: targets[0] } }, actions: callActions });
    // tiles routing to every page
    for (const t of targets) nodes.push({ type: 'block', id: id('tile'), block: 'tile@1', props: { query: qs[0], label: 'x', value: field(qs[0]), route: { route: t } } });
    // the declared plugin block, and an undeclared one
    for (const q of qs) nodes.push({ type: 'block', id: id('plug'), block: PLUGIN_BLOCK, props: { query: q, title: 'x', plugin: ps[0] ?? 'esign.request' }, actions: pluginActions });
    nodes.push({ type: 'block', id: id('undeclared'), block: 'plugin:evil@1', props: { query: qs[0], command: cs[0] } });
    // repeat over every query, template with a route and a hidden command
    for (const [i, q] of qs.entries()) nodes.push({ type: 'repeat', id: id('rep'), source: `evil_d${i}`, template: { type: 'block', id: id('rt'), block: 'tile@1', props: { source: `evil_d${i}`, label: 'x', value: field(q), route: { route: targets[i % targets.length] } } } });
    // filter bars and saved views over a table of every query, offering options from every other query
    for (const [i, q] of qs.entries()) {
      const t = id('ft');
      nodes.push(table(t, q));
      nodes.push({ type: 'block', id: id('fb'), block: 'filter-bar@1', props: { targets: [t], fields: [field(q), ...qs.map((o) => ({ field: field(q), query: o }))].slice(0, 8) } });
      nodes.push({ type: 'block', id: id('sv'), block: 'saved-views@1', props: { targets: [t] } });
      // a filter panel over the same table, its option lists read from every other query
      nodes.push({ type: 'block', id: id('fp'), block: 'filter-panel@1', props: { targets: [t], fields: qs.slice(0, 20).map((o) => ({ field: field(q), kind: 'ref', query: o })) } });
      void i;
    }
    // a bar over a table no role may read (an undeclared query): both must go
    const orphan = id('ft');
    nodes.push({ type: 'block', id: orphan, block: 'table@2', props: { query: 'q.undeclared.list', columns: ['id'], collapse: 'cards' } });
    nodes.push({ type: 'block', id: id('fb'), block: 'filter-bar@1', props: { targets: [orphan], fields: ['id'] } });
    nodes.push({ type: 'block', id: id('sv'), block: 'saved-views@1', props: { targets: [orphan] } });
    // drawers closing to every page: a reference inside a primitive, not a block's props
    for (const t of targets) nodes.push({ type: 'region', id: id('drw'), label: 'x', drawer: { open_on: 'id', close: { route: t } }, children: [table(id('dt'), qs[0])] });
    // tabs, one per query, plus a tab hidden by show_if
    nodes.push({ type: 'tabs', id: id('tabs'), tabs: [...qs.map((q, i) => ({ id: id('tab'), label: 'x', children: [table(id('tt'), q)] })), { id: id('tab'), label: 'x', ...hide, children: [table(id('tt'), qs[0])] }] });
    return nodes;
  };
  const readers = [...new Set(Object.values(oracle.queries).flat())];
  // a page header (page-header@1) on every page with every kind of action (hidden while rules are kept); stripped, those
  // actions make the page worth linking for whoever may use one of them (the oracle's page rule counts them)
  const users = [...new Set([...readers, ...Object.values(oracle.commands).flat(), ...Object.values(oracle.plugins).flat(), ...Object.values(oracle.calls).flat()])];
  const headerActions = [...cmdActions(cs.slice(0, 1)), ...pluginActions.slice(0, 1), ...callActions.slice(0, 1)].map((a) => ({ ...a, ...hide }));
  for (const [pid, p] of Object.entries<any>(b.pages)) {
    if (pid.startsWith('page.evil_')) continue;
    if (o.stripped) ext.pages[pid] = users;
    p.__header = { type: 'block', id: 'evil_header', block: 'page-header@1', props: { title: 'x', subtitle: 'x' }, actions: [...headerActions, { route: targets[0], ...hide }] };
    p.data = { ...(p.data ?? {}), ...Object.fromEntries(qs.map((q, i) => [`evil_d${i}`, { query: q }])) };
    // hidden behind show_if:false, and the same tree again behind show_if on each node
    const a = { type: 'stack', id: id('hid'), ...hide, children: hidden() };
    const bnodes = hidden().map((n) => ({ ...n, ...hide }));
    const header = p.__header;
    delete p.__header;
    p.layout = { type: 'stack', id: 'evil_root', children: [header, p.layout, a, { type: 'region', id: id('reg'), label: 'x', children: bnodes }] };
  }
  f.navigation.items.push(...targets.map((t, i) => ({ id: `evil_nav_${i}`, label: 'x', icon: 'help', route: t, ...(i % 2 ? hide : {}) })));
  // items gated on every query (`requires_query`, a reference under a key that is not a kind name)
  f.navigation.items.push(...qs.map((q, i) => ({ id: `evil_req_${i}`, label: 'x', icon: 'help', route: targets[i % targets.length], requires_query: q })));
  f.navigation.quick_actions = [...(f.navigation.quick_actions ?? []), ...cs.map((c) => ({ command: c, ...hide })), ...pluginActions, ...callActions];
  // the shell's search: a source over every query, each opening one of the target pages (more than the schema's four:
  // the walk, not the limit, must keep what a principal may not read or open out of the document)
  f.navigation.search = { sources: [...(f.navigation.search?.sources ?? []), ...qs.map((q, i) => ({ id: `evil_search_${i}`, label: 'x', query: q, label_field: 'id', route: targets[i % targets.length] }))] };
  return { bundle: b, oracle: ext };
}

const summary = (r: Run) => `${r.docs} documents, ${r.refs} references (${Object.entries(r.byKind).map(([k, n]) => `${k} ${n}`).join(', ')})`;

type Unit = { part: Part; tenant: string; id: string; name: string; fn: () => void };
/** Every unit of every part, for every tenant (whatever S4_SECURITY_TENANT says: the deal must not depend on it). */
const UNITS: Unit[] = [];
const unit = (part: Part, tenant: string, id: string, name: string, fn: () => void) =>
  UNITS.push({ part, tenant, id: tenant ? `${tenant}/${part}${id ? `/${id}` : ''}` : `${part}/${id}`, name, fn });

/** The clients of the stripped adversarial run, in groups of one job unit each (the self-test checks they are CLIENTS). */
const STRIPPED_GROUPS: string[][] = [['web-1'], ['web-1-plugins'], ['native-1.4'], ['native-1.0', 'native-0.9']];
const MUTATIONS = ['allow_all', 'skip_prop_walk', 'skip_target_binding'] as const;
const adversarialRun = (t: string, label: 'rules' | 'stripped', clients: ClientManifest[] = CLIENTS) => {
  const { bundle, oracle: ext } = adversarial(bundleFor(t).bundle, ORACLE[t], { stripped: label === 'stripped' });
  if (label === 'stripped') strip(bundle);
  const r = run(bundle, ext, `${t}+evil/${label}`, {}, clients);
  console.log(`ADVERSARIAL ${t} ${label}${clients === CLIENTS ? '' : ` ${clients.map((c) => c.id).join(',')}`}: ${summary(r)}, ${r.violations.length} violations`);
  assert.deepEqual(r.violations.slice(0, 20), []);
  assert.ok(r.refs > 1000, 'the overlay must actually put references in front of the checker');
};

for (const t of listTenants()) {
  const oracle = ORACLE[t];
  unit('oracle', t, '', `${t}: every reference in every document is allowed by the oracle (rules kept and stripped)`, () => {
    for (const [label, b] of [['rules', bundleFor(t).bundle], ['stripped', strip(bundleFor(t).bundle)]] as const) {
      const r = run(b, oracle, `${t}/${label}`);
      console.log(`SECURITY ${t} ${label}: ${summary(r)}, ${r.violations.length} violations`);
      assert.deepEqual(r.violations.slice(0, 20), []);
      assert.ok(r.docs > 100);
    }
  });

  // The adversarial overlay with its rules kept, then stripped: one unit per client group (each group's run is the
  // same check on its own documents; together they are every client, as in one run). Each group must still put over
  // 1000 references in front of the checker: native-0.9 compiles nothing with rules stripped, so it shares a group.
  const what = 'adversarial overlay (repeat, tabs, fallbacks, plugin blocks, variants, nav) exposes nothing beyond the oracle';
  unit('adversarial', t, 'rules', `${t}: ${what} (rules kept)`, () => adversarialRun(t, 'rules'));
  for (const g of STRIPPED_GROUPS)
    unit('adversarial', t, `stripped/${g.join('+')}`, `${t}: ${what} (rules stripped, clients ${g.join(', ')})`,
      () => adversarialRun(t, 'stripped', CLIENTS.filter((c) => g.includes(c.id))));

  for (const m of MUTATIONS)
    unit('mutation', t, m, `${t}: mutation check: with pruning disabled (${m}) the security check goes red`, () => {
      const { bundle, oracle: ext } = adversarial(bundleFor(t).bundle, oracle, { stripped: true });
      strip(bundle);
      const r = run(bundle, ext, `${t}+evil/${m}`, { unsafeMutation: m }, CLIENTS.filter((c) => c.id === 'web-1' || c.id === 'native-1.0'));
      console.log(`MUTATION ${t} ${m}: ${r.violations.length} violations, e.g. ${r.violations[0]}`);
      assert.ok(r.violations.length > 0, `${m}: the checker found nothing with pruning disabled`);
    });
}

// Modules (gap 4): each tenant again with each module its config uses switched off. Nothing that module provides may
// reach a document (oracle: the pack's module manifests, read by the test itself), with the adversarial overlay
// putting every query and command everywhere; with module pruning disabled the same check goes red. One unit for the
// check and one for the mutation, per tenant and module.
const usedModules = (b: Bundle) => {
  const t = b.files.tenant;
  const ents = [...Object.values<any>(t.queries).map((q) => q.entity), ...t.commands.map((c: string) => c.split('.')[0])];
  return [...new Set(ents.map((e) => MODULES.entity[e]).filter(Boolean))].sort();
};
const without = (b: Bundle, m: string): Bundle => {
  b.files.tenant.modules = (b.files.tenant.modules ?? []).filter((x: string) => x !== m);
  return b;
};
const evilWithout = (t: string, m: string) => {
  const { bundle, oracle: ext } = adversarial(without(bundleFor(t).bundle, m), ORACLE[t], { stripped: true });
  strip(bundle);
  return { bundle, ext };
};
for (const t of listTenants()) {
  const oracle = ORACLE[t];
  const mods = usedModules(bundleFor(t).bundle);
  if (mods.length === 0) unit('modules', t, 'none', `${t}: the tenant uses a module`, () => assert.ok(false, 'the tenant uses a module'));
  for (const m of mods) {
    unit('modules', t, `${m}/check`, `${t}: with module ${m} switched off, nothing it provides reaches any document (adversarial overlay, oracle)`, () => {
      const plain = run(without(bundleFor(t).bundle, m), oracle, `${t}-${m}/rules`);
      const { bundle, ext } = evilWithout(t, m);
      const evil = run(bundle, ext, `${t}-${m}+evil/stripped`, {}, CLIENTS.filter((c) => c.id === 'web-1' || c.id === 'native-1.0'));
      console.log(`MODULE OFF ${t} -${m}: ${summary(plain)}; adversarial ${summary(evil)}; ${plain.violations.length + evil.violations.length} violations`);
      assert.deepEqual([...plain.violations, ...evil.violations].slice(0, 20), []);
      // Not vacuous even when nothing is left (a tenant made only of this module): the mutation unit must go red.
      assert.ok(evil.docs > 0, 'documents were compiled');
    });
    unit('modules', t, `${m}/mutation`, `${t}: with module ${m} switched off and module pruning disabled, the check goes red`, () => {
      const { bundle, ext } = evilWithout(t, m);
      const mutated = run(bundle, ext, `${t}-${m}+evil/ignore_modules`, { unsafeMutation: 'ignore_modules' }, CLIENTS.filter((c) => c.id === 'web-1'));
      console.log(`MUTATION ${t} -${m} ignore_modules: ${mutated.violations.length} violations, e.g. ${mutated.violations[0]}`);
      assert.ok(mutated.violations.length > 0, 'ignore_modules: the checker found nothing with module pruning disabled');
    });
  }
}

unit('oracle', '', 'coverage', 'oracle covers every query, command, plugin and module route the tenants declare', () => {
  for (const t of TENANTS) {
    const { bundle } = bundleFor(t);
    for (const q of Object.keys(bundle.files.tenant.queries)) assert.ok(q in ORACLE[t].queries, `${t}: ${q}`);
    for (const c of bundle.files.tenant.commands) assert.ok(c in ORACLE[t].commands, `${t}: ${c}`);
    for (const p of bundle.files.tenant.plugins ?? []) assert.ok(p in ORACLE[t].plugins, `${t}: ${p}`);
    for (const c of bundle.files.tenant.calls ?? []) assert.ok(c in ORACLE[t].calls && c in CALL_ENTITY, `${t}: ${c}`);
  }
});

const WEIGHTS: Record<string, number> = JSON.parse(readFileSync(new URL('./security-weights.json', import.meta.url), 'utf8'));
/** A unit's measured seconds; a unit not measured yet counts as its part's median (60 when none is measured). */
const weightOf = (part: Part) => {
  const known = UNITS.filter((u) => u.part === part && u.id in WEIGHTS).map((u) => WEIGHTS[u.id]).sort((a, b) => a - b);
  const median = known.length ? known[Math.floor(known.length / 2)] : 60;
  return (id: string) => WEIGHTS[id] ?? median;
};
/** Longest first, each to the least loaded shard (ties: the lower shard, then the unit id): shards 1..n. */
export function deal(ids: string[], n: number, weight: (id: string) => number): Map<string, number> {
  const order = [...ids].sort((a, b) => weight(b) - weight(a) || (a < b ? -1 : a > b ? 1 : 0));
  const load = new Array<number>(n).fill(0);
  const out = new Map<string, number>();
  for (const id of order) {
    let k = 0;
    for (let i = 1; i < n; i++) if (load[i] < load[k]) k = i;
    out.set(id, k + 1);
    load[k] += weight(id);
  }
  return out;
}
const dealt = (part: Part) => {
  const ids = UNITS.filter((u) => u.part === part).map((u) => u.id);
  return { ids, shardOf: deal(ids, SHARDS[part], weightOf(part)) };
};

let registered = 0;
for (const part of PARTS) {
  if (PART && PART !== part) continue;
  const { shardOf } = dealt(part);
  for (const u of UNITS.filter((x) => x.part === part)) {
    if (K && shardOf.get(u.id) !== K) continue;
    if (ONLY && u.tenant && u.tenant !== ONLY) continue;
    test(u.name, u.fn);
    registered++;
  }
}

// The deal itself (cheap, in the one oracle job and in a full local run): every unit of a part runs in exactly one of
// its shards, unit ids are unique, and no shard is empty (an empty job would pass with zero tests).
if (!PART || PART === 'oracle') {
  registered++;
  test('every unit of every security part runs in exactly one of its shards, and every shard has units', () => {
    const ids = new Set(UNITS.map((u) => u.id));
    const stale = Object.keys(WEIGHTS).filter((k) => !ids.has(k));
    assert.deepEqual(stale, [], 'every security-weights.json key is a unit id (a stale weight places nothing)');
    assert.ok(Object.values(WEIGHTS).every((v) => Number.isFinite(v) && v >= 0), 'every weight is a number of seconds');
    const grouped = STRIPPED_GROUPS.flat();
    assert.deepEqual([...grouped].sort(), CLIENTS.map((c) => c.id).sort(), 'the stripped client groups are every client, once each');
    for (const part of PARTS) {
      const { ids, shardOf } = dealt(part);
      assert.equal(new Set(ids).size, ids.length, `${part}: unit ids are unique`);
      assert.deepEqual([...shardOf.keys()].sort(), [...ids].sort(), `${part}: every unit is dealt`);
      for (let k = 1; k <= SHARDS[part]; k++) assert.ok([...shardOf.values()].includes(k), `${part}: shard ${k}/${SHARDS[part]} has units`);
      assert.ok([...shardOf.values()].every((k) => k >= 1 && k <= SHARDS[part]), `${part}: shards 1..${SHARDS[part]} only`);
    }
  });
}
if (registered === 0) throw new Error(`no security test in this job (part ${PART || 'all'}, shard ${SHARD || 'all'}, tenant ${ONLY || 'all'})`);
