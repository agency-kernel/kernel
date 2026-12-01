// Design rule: every prop that references a command, query, page data source, route, plugin action or module route
// is declared as such in its schema (the `ref` role). The pruner, the validator and the oracle all go by these
// declarations, never by a list of key names: a reference must never hide under another name in a document the
// oracle reads, and a ref name must never be used for a plain value.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { z } from 'zod';
import { Action, BindingRef, BLOCK_PROPS, CallId, map, NON_ACCESS_REF_KINDS, REF_FREE_KEYS, CommandId, DENY, Navigation, Page, PageId, PluginId, QueryId, REF_KINDS, refFields, roleFields, RouteRef, QueryRef, Label, pluginBlockSchema, Screens, ThemeOverlay, unwrap, walkValue } from '@s4/schema';

/** References the compiler reads and never sends (it turns them into a decision): not named by kind, never in a doc. */
const COMPILE_TIME_ONLY = new Set(['navigation:items[].requires_query', 'screens:home', 'screens:routes{}.variants[].page']);
/** Plain values that carry a ref name: the page's own address (`/planning`), outside every tree the oracle reads. */
const PLAIN_NAMED = new Set(['page:route']);

test('every schema a document is compiled from declares its references by their kind name', () => {
  const seen: string[] = [];
  const schemas = { ...BLOCK_PROPS, action: Action, page: Page, navigation: Navigation, screens: Screens, theme: ThemeOverlay };
  for (const [name, schema] of Object.entries(schemas)) {
    for (const f of roleFields(schema).filter((f) => f.meta.ref)) {
      const kind = f.meta.ref!;
      seen.push(`${name}:${f.path}:${kind}`);
      // brand files and form bindings are no access ids: they sit under their own names (logo.full, a field name)
      if ((NON_ACCESS_REF_KINDS as readonly string[]).includes(kind) || COMPILE_TIME_ONLY.has(`${name}:${f.path}`)) continue;
      assert.equal(f.name, kind, `${name}: ${f.path} is a ${kind} ref under another name`);
    }
    for (const p of refFields(schema, { plain: true }))
      assert.ok(!REF_KINDS.includes(p.name as any) || PLAIN_NAMED.has(`${name}:${p.path}`), `${name}: ${p.path} uses a ref name for a plain value`);
  }
  for (const k of REF_KINDS) assert.ok(seen.some((s) => s.endsWith(`:${k}`)), `no schema declares a ${k} ref`);
  console.log(`REFS ${seen.length} typed reference fields over ${Object.keys(schemas).length} schemas`);
});

/** Fields typed with a raw id (a page, query, command, call or plugin id) but no `ref` role: the walk would never check
 *  them. Each listed exception says why it is not a reference. */
const RAW_IDS = new Map<unknown, string>([[PageId, 'page id'], [QueryId, 'query id'], [CommandId, 'command id'], [CallId, 'call id'], [PluginId, 'plugin id']]);
const NOT_A_REFERENCE = new Set(['page:id']); // the page's own id
function rawIdFields(schema: any): string[] {
  const out: string[] = [];
  const seen = new Set<unknown>();
  const visit = (sch: any, path: string) => {
    const { t, meta } = unwrap(sch);
    if (meta.ref) return;
    if (RAW_IDS.has(t)) return void out.push(`${path} (${RAW_IDS.get(t)})`);
    const d = t?._zod?.def;
    if (!d || seen.has(t)) return;
    seen.add(t);
    if (d.type === 'object') for (const [k, v] of Object.entries<any>(d.shape)) visit(v, path ? `${path}.${k}` : k);
    else if (d.type === 'array') visit(d.element, `${path}[]`);
    else if (d.type === 'record') visit(d.valueType, `${path}{}`);
    else if (d.type === 'union') for (const o of d.options) visit(o, path);
    seen.delete(t);
  };
  visit(schema, '');
  return out;
}

test('no reachable field holds a raw page, query, command, call or plugin id without the ref role', () => {
  const schemas = { ...BLOCK_PROPS, action: Action, page: Page, navigation: Navigation, screens: Screens, theme: ThemeOverlay };
  const found = Object.entries(schemas).flatMap(([name, sch]) => rawIdFields(sch).map((f) => `${name}:${f}`)).filter((f) => !NOT_A_REFERENCE.has(f.replace(/ \(.*\)$/, '')));
  assert.deepEqual(found, []);
  // and the check can fail
  assert.deepEqual(rawIdFields(z.object({ next: PageId })), ['next (page id)']);
});

test('the walk finds a reference by its schema role, whatever its key: a renamed ref cannot escape pruning', () => {
  // a prop named neither `route` nor anything the old key list knew
  const schema = z.object({ home: RouteRef, extra: z.object({ lookup: QueryRef, title: Label }).strict().optional() }).strict();
  const deny = { ref: () => false };
  assert.deepEqual(walkValue(z.array(RouteRef), ['page.x'], deny), [], 'a reference the principal is refused is never kept');
  assert.equal(walkValue(schema, { home: 'page.x' }, deny), DENY, 'a denied required ref under any name denies its holder');
  const kept = walkValue(schema, { home: 'page.x', extra: { lookup: 'q.y', title: { t: 'k' } } }, { ref: (k) => k === 'route', label: () => 'text' }) as any;
  assert.deepEqual(kept, { home: 'page.x' }, 'an optional object holding a denied ref goes alone');
  const labelled = walkValue(schema, { home: 'page.x', extra: { lookup: 'q.y', title: { t: 'k' } } }, { ref: () => true, label: () => 'text' }) as any;
  assert.equal(labelled.extra.title, 'text', 'a label is found by its role');
});

test('an essential part denied takes its holder with it; a map keeps its keys as names', () => {
  const ok = (kind: string) => kind !== 'route';
  // a command whose form the principal may not open: no button at all
  assert.equal(walkValue(Action, { command: 'x.y', form: { route: 'page.f' } }, { ref: ok }), DENY, 'a command whose form the principal may not open is denied whole');
  // an on_success route the principal may not open: the action stays, without it
  assert.deepEqual(walkValue(Action, { command: 'x.y', on_success: { route: 'page.f' } }, { ref: ok }), { command: 'x.y' });
  // deny by default: a value its schema does not describe (a plugin action where only commands are allowed) goes
  assert.deepEqual(walkValue(z.array(Action.options[0]), [{ plugin: 'esign.request', label: 'x' }], { ref: () => true }), [], 'a plugin action where only commands are allowed goes');
  // argument bindings named like refs are names, never references
  assert.deepEqual(walkValue(Action, { command: 'x.y', args: { route: 'row.id', query: 'row.q' } }, { ref: ok }), { command: 'x.y', args: { route: 'row.id', query: 'row.q' } });
});

test('deny by default: a value that is not what its schema says is denied, never passed on', () => {
  const allow = { ref: () => true };
  const holder = z.object({ route: RouteRef }).strict();
  assert.equal(walkValue(holder, { route: 'page.a', extra: 'x' }, allow), DENY, 'a key its strict schema does not declare denies the value');
  assert.equal(walkValue(holder, { route: 5 }, allow), DENY, 'a reference that is not a string id');
  assert.equal(walkValue(holder, { route: null }, allow), DENY, 'a null reference is no string id');
  // (read through `d.shape[k]`, such a key found Object's own member: a crash or a pass-through, never a denial)
  const caught = (f: () => unknown) => {
    try {
      return f();
    } catch (e) {
      return e;
    }
  };
  for (const k of ['constructor', 'toString', '__proto__'])
    assert.equal(caught(() => walkValue(holder, JSON.parse(`{"route":"page.a","${k}":"x"}`), allow)), DENY, `an undeclared key named like an Object prototype member (${k})`);
  assert.equal(walkValue(Action, { weird: 'x' }, allow), DENY, 'a value matching no option of a union');
  assert.equal(walkValue(holder, ['page.a'], allow), DENY, 'an array where an object is declared');
  assert.equal(walkValue(z.array(Label), { a: 'x' }, allow), DENY, 'an object where a list is declared');
  assert.equal(walkValue(z.record(z.string(), z.string()), ['x'], allow), DENY, 'a list where a map is declared');
  assert.equal(walkValue(z.tuple([RouteRef, RouteRef]), 'page.a', allow), DENY, 'a string where a tuple is declared');
  // a denied element goes alone from a list; a denied member denies its tuple
  const deny = { ref: (_k: string, id: string) => id !== 'page.no' };
  assert.deepEqual(walkValue(z.array(holder), [{ route: 'page.ok' }, { route: 'page.no' }], deny), [{ route: 'page.ok' }], 'a denied list element is dropped');
  assert.equal(walkValue(z.tuple([RouteRef, RouteRef]), ['page.ok', 'page.no'], deny), DENY, 'a denied tuple member denies the tuple');
});

test('plugin blocks get a strict schema from their declaration', () => {
  const s = pluginBlockSchema({ props: { query: 'query', title: 'label', plugin: 'plugin' } });
  assert.equal(s.safeParse({ query: 'q.a', title: 'x', plugin: 'esign.request' }).success, true);
  assert.equal(s.safeParse({ query: 'q.a', command: 'invoice.void' }).success, false, 'undeclared prop accepted');
  assert.deepEqual(refFields(s).map((f) => f.kind).sort(), ['plugin', 'query']);
  assert.throws(() => pluginBlockSchema({ props: { open: 'command' } }), /ref name/);
});

/** Every record of a schema with its key name: whether it has the `map` role and whether its values hold a reference,
 *  and every field sitting under a free key (REF_FREE_KEYS) that holds a reference anywhere inside. */
function mapsOf(schema: any): { maps: { name: string; path: string; map: boolean; refs: boolean }[]; refsUnderFree: string[] } {
  const maps: { name: string; path: string; map: boolean; refs: boolean }[] = [];
  const refsUnderFree: string[] = [];
  const FREE = new Set<string>(REF_FREE_KEYS);
  const seen = new Set<unknown>();
  const visit = (sch: any, name: string, path: string) => {
    const { t, meta } = unwrap(sch);
    const access = (k: string) => !(NON_ACCESS_REF_KINDS as readonly string[]).includes(k);
    if (FREE.has(name) && ((meta.ref && access(meta.ref)) || refFields(sch).some((r) => access(r.kind)))) refsUnderFree.push(path);
    if (meta.ref || meta.is === 'label') return;
    const d = t?._zod?.def;
    if (!d || seen.has(t)) return;
    seen.add(t);
    if (d.type === 'record') maps.push({ name, path, map: meta.is === 'map', refs: refFields(d.valueType).length > 0 });
    if (d.type === 'object') for (const [k, v] of Object.entries<any>(d.shape)) visit(v, k, path ? `${path}.${k}` : k);
    else if (d.type === 'array') visit(d.element, name, `${path}[]`);
    else if (d.type === 'record') visit(d.valueType, name, `${path}{}`);
    else if (d.type === 'union') for (const o of d.options) visit(o, name, path);
    seen.delete(t);
  };
  visit(schema, '', '');
  return { maps, refsUnderFree };
}

test('every free-key map sits under a free key, and no access reference sits under one (f0a #10)', () => {
  // The readers of compiled documents that go by key (reachability, the runtime strings and module routes a document
  // ships, the query budget) skip REF_FREE_KEYS. A map of names or bindings under another key would be read as
  // references (`reason.params.call` shipping a module route); a reference under a free key would be skipped.
  const FREE = new Set<string>(REF_FREE_KEYS);
  const schemas = { ...BLOCK_PROPS, action: Action, page: Page, navigation: Navigation, screens: Screens, theme: ThemeOverlay };
  const notFree: string[] = [];
  const hidden: string[] = [];
  for (const [name, sch] of Object.entries(schemas)) {
    const { maps, refsUnderFree } = mapsOf(sch);
    for (const m of maps) if (m.map && !m.refs && !FREE.has(m.name)) notFree.push(`${name}:${m.path}`);
    hidden.push(...refsUnderFree.map((p) => `${name}:${p}`));
  }
  assert.deepEqual(notFree, [], 'a free-key map under a key the document readers do not skip');
  assert.deepEqual(hidden, [], 'an access reference under a free key, which the document readers skip');
  // and both checks can fail
  const bad = mapsOf(z.object({ extra: map(z.string()), args: z.object({ route: RouteRef }), values: map(BindingRef) }));
  assert.deepEqual(bad.maps.filter((m) => m.map && !m.refs && !FREE.has(m.name)).map((m) => m.path), ['extra']);
  assert.deepEqual(bad.refsUnderFree, ['args']);
});

test('an edit form whose record the principal may not read is denied; a ref field whose picker it may not search goes (f0a #10 SHOULD 2)', () => {
  const form = BLOCK_PROPS['form@2'];
  const deny = (q: string) => ({ ref: (kind: string, id: string) => !(kind === 'query' && id === q) });
  const edit = { entity: 'learner', mode: 'edit', command: 'learner.update', record: { query: 'q.learner.one', args: { id: 'params.id' } }, layout: [{ fields: ['first_name'] }] };
  assert.equal(walkValue(form, edit, deny('q.learner.one') as any), DENY, 'no record to load: no edit form');
  assert.notEqual(walkValue(form, edit, deny('q.other') as any), DENY);
  const create = { entity: 'learner', mode: 'create', command: 'learner.create', layout: [{ fields: ['first_name', { field: 'group_id', picker: { query: 'q.groups.list' } }] }] };
  const out: any = walkValue(form, create, deny('q.groups.list') as any);
  assert.deepEqual(out.layout[0].fields, ['first_name'], 'the ref field without its picker is not sent');
});

test('a form value the principal may not read denies the form; one it may read is kept (f0a #11)', () => {
  const form = BLOCK_PROPS['form@2'];
  const create = { entity: 'learner', mode: 'create', command: 'learner.create', layout: [{ fields: ['first_name'] }], values: { site_id: 'params.site', level: "'high'" } };
  const decide = (refused: string) => ({ ref: (kind: string, id: string) => !(kind === 'binding' && id === refused) });
  assert.deepEqual((walkValue(form, create, decide('params.other') as any) as any).values, create.values, 'every value readable: kept as is');
  assert.equal(walkValue(map(BindingRef), { a: 'params.site', b: "'x'" }, decide('params.site') as any), DENY, 'a refused binding denies the map holding it');
  assert.equal(walkValue(form, create, decide('params.site') as any), DENY, 'a refused form value denies the form');
});
