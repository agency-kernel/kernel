// k-overlay-in-apps (ADR 030 decision 11): the tenant's live screen changes applied over a compiled document. Drop and
// reorder only: nothing is added, a create's required field stays in its form, another page's entries do nothing.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import type { ScreenDoc } from '@s4/schema';
import { applyOverlay, createRecordsApi, partialOrder, type LiveOverlay } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const { bundle } = bundleFor('oakridge-tutoring');
const learners = () => compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc as ScreenDoc;
const find = (n: any, id: string): any => (n?.id === id ? n : [...(n?.children ?? []), ...(n?.primary ?? []), ...(n?.secondary ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map((c: any) => find(c, id)).find(Boolean));
const ids = (n: any) => (n.children ?? []).map((c: any) => c.id);
const cols = (doc: any) => find(doc.root, 'list').props.columns.map((c: any) => c.field ?? c);
const live = (over: Partial<LiveOverlay>): LiveOverlay => ({ version: 3, nodes: [], labels: {}, menu: {}, ...over });

test('overlay-in-apps: a partial order puts the listed ids first, then the rest in their own order', () => {
  assert.deepEqual(partialOrder(['a', 'b', 'c', 'd'], ['c', 'a'], (x) => x), ['c', 'a', 'b', 'd']);
  assert.deepEqual(partialOrder(['a', 'b'], ['z', 'b'], (x) => x), ['b', 'a'], 'an id the list lacks is ignored');
  assert.deepEqual(partialOrder(['a', 'b'], undefined, (x) => x), ['a', 'b']);
});

test('overlay-in-apps: a hidden node goes, hidden columns go, the order holds, children reorder', () => {
  const doc = applyOverlay(learners(), live({ nodes: [
    { page: 'page.learners', node: 'kpis', hidden: true },
    { page: 'page.learners', node: 'list', hide_fields: ['mode'], field_order: ['status', 'first_name'] },
    { page: 'page.learners', node: 'root', child_order: ['list', 'filters'] },
  ] }));
  assert.equal(find(doc.root, 'kpis'), undefined, 'OVERLAY HIDDEN NODE GONE');
  assert.deepEqual(cols(doc), ['status', 'first_name', 'last_name', 'level', 'created_at'], 'OVERLAY COLUMNS DROPPED AND ORDERED');
  assert.deepEqual(ids(doc.root).slice(0, 2), ['list', 'filters'], 'OVERLAY CHILD ORDER');
});

test('overlay-in-apps: nothing is added, and another page\'s entries change nothing', () => {
  const before = learners();
  const doc = applyOverlay(before, live({ nodes: [
    { page: 'page.learners', node: 'list', field_order: ['birth_date', 'no_such_field'] },
    { page: 'page.learners', node: 'no_such_node', hidden: true },
    { page: 'page.sessions', node: 'list', hide_fields: ['last_name'] },
  ] }));
  assert.deepEqual(cols(doc), cols(before), 'OVERLAY NEVER ADDS A FIELD');
  assert.deepEqual(ids(doc.root), ids(before.root));
  assert.equal(applyOverlay(before, null), before, 'no live changes: the document as compiled');
});

test('overlay-in-apps: a field a create requires stays in its form; other form fields can go', () => {
  const required = (entity: string, f: string) => entity === 'learner' && (f === 'first_name' || f === 'last_name');
  const doc = applyOverlay(learners(), live({ nodes: [{ page: 'page.learners', node: 'new_form', hide_fields: ['first_name', 'notes', 'email'] }] }), required);
  const fields = find(doc.root, 'new_form').props.layout.flatMap((g: any) => g.fields.map((f: any) => f.field ?? f));
  assert.ok(fields.includes('first_name'), 'OVERLAY KEEPS A REQUIRED FIELD');
  assert.ok(!fields.includes('email') && !fields.includes('notes'));
  assert.equal(find(doc.root, 'new_form').props.layout.length, 2, 'a group left empty is dropped');
});

test('overlay-in-apps: label texts and the menu (order, hidden by page id)', () => {
  const before = learners();
  const key = Object.keys(before.strings).find((k) => k.startsWith('toast.'))!;
  const doc = applyOverlay(before, live({ labels: { [key]: 'Saved for you' }, menu: { order: ['page.cohorts'], hidden: ['page.settings'] } }));
  assert.equal(doc.strings[key], 'Saved for you', 'OVERLAY LABEL TEXT');
  assert.deepEqual(doc.nav.items.map((i) => i.route), ['page.cohorts', 'page.reports', 'page.learners'], 'OVERLAY MENU ORDER AND HIDDEN');
});

// ADR 030 decision 11, point 3 of the answer: two roles get different bodies, so the live changes are kept per
// principal (the api of one token), never shared with the next sign-in in the same browser session.
test('overlay-in-apps: the cached live changes are per principal: a second sign-in reads its own', async () => {
  const seen: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (_u: string, init: any) => {
    const who = String(init?.headers?.authorization ?? '');
    seen.push(who);
    return new Response(JSON.stringify({ version: 1, nodes: [], labels: { who }, menu: {} }), { status: 200 });
  }) as any;
  try {
    const t = { tenant: 't', queries: {}, commands: {} } as any;
    const a = createRecordsApi(t, ['manager'], '', 'tok-a');
    const b = createRecordsApi(t, ['tutor'], '', 'tok-b');
    assert.equal((await a.liveOverlay('learner'))?.labels.who, 'Bearer tok-a');
    assert.equal((await a.liveOverlay('learner'))?.labels.who, 'Bearer tok-a');
    assert.equal((await b.liveOverlay('learner'))?.labels.who, 'Bearer tok-b', 'OVERLAY CACHE PER PRINCIPAL');
    assert.deepEqual(seen, ['Bearer tok-a', 'Bearer tok-b'], 'read once per principal and entity');
  } finally {
    globalThis.fetch = real;
  }
});

// rev7 #43 NIT 4: a failed read is not kept (the next page asks again), and a read that never answers gives up after
// the time limit (the page then shows as compiled, never blank).
test('overlay-in-apps: a failed read is asked again; a read that never answers ends at the time limit', async () => {
  const real = globalThis.fetch;
  let n = 0;
  globalThis.fetch = (async (_u: string, init: any) => {
    n++;
    if (n === 1) return new Response('{}', { status: 503 });
    if (n === 2) return new Response(JSON.stringify({ version: 2, nodes: [], labels: {}, menu: {} }), { status: 200 });
    return new Promise((_, fail) => init.signal.addEventListener('abort', () => fail(new Error('aborted'))));
  }) as any;
  try {
    const t = { tenant: 't', queries: { q: { entity: 'learner', kind: 'list' } }, commands: {} } as any;
    const a = createRecordsApi(t, ['manager'], '', 'tok', { liveWaitMs: 50 });
    assert.equal(await a.liveOverlay('learner'), null);
    assert.equal((await a.liveOverlay('learner'))?.version, 2, 'OVERLAY A FAILURE IS NOT KEPT');
    assert.equal(await a.liveOverlay('session'), null, 'OVERLAY A READ ENDS AT THE TIME LIMIT');
  } finally {
    globalThis.fetch = real;
  }
});

// rev7 #43 MUST 1: the menu is read once per principal, from the first entity that answers, whatever the page reads.
test('overlay-in-apps: the live menu comes from the first entity that answers and is kept', async () => {
  const real = globalThis.fetch;
  const asked: string[] = [];
  globalThis.fetch = (async (u: string) => {
    asked.push(u);
    if (u.includes('/v1/screens/report_section/')) return new Response(JSON.stringify({ version: 1, nodes: [], labels: {}, menu: { hidden: ['page.cohorts'] } }), { status: 200 });
    return new Response('{"code":"entity.unknown"}', { status: 422 });
  }) as any;
  try {
    const t = { tenant: 't', queries: { a: { entity: 'learner', kind: 'list' }, b: { entity: 'report_section', kind: 'list' }, c: { entity: 'occurrence', kind: 'list' } }, commands: {} } as any;
    const a = createRecordsApi(t, ['tutor'], '', 'tok');
    assert.deepEqual(await a.liveMenu(), { hidden: ['page.cohorts'] }, 'OVERLAY MENU ON EVERY PAGE');
    assert.deepEqual(await a.liveMenu(), { hidden: ['page.cohorts'] });
    assert.equal(asked.length, 2, `read once: ${asked}`);
  } finally {
    globalThis.fetch = real;
  }
});

// rev6 #52 MUST 1: one time limit for the whole menu search. With several entities that never answer, the menu gives
// up after that limit once, not once per entity (8 entities took 40 s before).
test('overlay-in-apps: the live menu search ends at one time limit, however many entities never answer', async () => {
  const real = globalThis.fetch;
  let asked = 0;
  globalThis.fetch = ((_u: string, init: any) => {
    asked++;
    return new Promise((_, fail) => init.signal.addEventListener('abort', () => fail(new Error('aborted'))));
  }) as any;
  try {
    const queries = Object.fromEntries(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'].map((k) => [k, { entity: `entity_${k}`, kind: 'list' }]));
    const t = { tenant: 't', queries, commands: {} } as any;
    const a = createRecordsApi(t, ['manager'], '', 'tok', { liveWaitMs: 100 });
    const start = Date.now();
    assert.equal(await a.liveMenu(), null);
    const took = Date.now() - start;
    assert.ok(took < 300, `OVERLAY MENU ONE TIME LIMIT: ${took} ms for ${asked} entities`);
  } finally {
    globalThis.fetch = real;
  }
});

// G-PCL-17 (1): only a query that reads a blueprint's records names an entity with screens (a directory reads one,
// rev8 #110). An inbox or settings query is a source of its own: its live changes are never asked for (the server
// would refuse them, entity.unknown, a console error on every page with the bell).
test('overlay-in-apps: the live changes are read for blueprint entities only, never an inbox or settings source', async () => {
  const { pageEntities } = await import('@s4/runtime');
  const queries = { 'q.inbox': { entity: 'inbox', kind: 'inbox' }, 'q.settings': { entity: 'settings', kind: 'settings' }, 'q.l': { entity: 'learner', kind: 'list' }, 'q.o': { entity: 'occurrence', kind: 'one' }, 'q.people': { entity: 'individual', kind: 'directory' } };
  const doc: any = { data: { s: { query: 'q.settings' } }, root: { type: 'stack', id: 'r', children: [{ type: 'block', id: 'b', block: 'inbox@1', props: { query: 'q.inbox' } }, { type: 'block', id: 'l', block: 'table@2', props: { query: 'q.l' } }, { type: 'block', id: 'o', block: 'detail@1', props: { query: 'q.o' } }, { type: 'block', id: 'p', block: 'directory@1', props: { query: 'q.people' } }] } };
  assert.ok(pageEntities(doc, queries).includes('individual'), "OVERLAY LIVE READS A DIRECTORY'S BLUEPRINT");
  assert.deepEqual(pageEntities(doc, queries), ['individual', 'learner', 'occurrence'], 'OVERLAY LIVE READS BLUEPRINT ENTITIES ONLY');
  const real = globalThis.fetch;
  const asked: string[] = [];
  globalThis.fetch = (async (u: string) => {
    asked.push(u);
    return new Response('{"code":"entity.unknown"}', { status: 422 });
  }) as any;
  try {
    const t = { tenant: 't', queries: { a: { entity: 'inbox', kind: 'inbox' }, b: { entity: 'settings', kind: 'settings' }, c: { entity: 'learner', kind: 'list' } }, commands: {} } as any;
    assert.equal(await createRecordsApi(t, ['manager'], '', 'tok').liveMenu(), null);
    assert.deepEqual(asked, ['/v1/screens/learner/live'], 'OVERLAY MENU READS BLUEPRINT ENTITIES ONLY');
  } finally {
    globalThis.fetch = real;
  }
});

// rev6 #56 NIT 1: each read races the time left. A first entity that fails late and a second that never answers end
// at the one limit, not at the late failure plus a whole limit of the second read's own.
test('overlay-in-apps: a read started late in the menu search gets only the time left', async () => {
  const real = globalThis.fetch;
  let asked = 0;
  globalThis.fetch = ((_u: string, init: any) => {
    asked++;
    if (asked === 1) return new Promise((done) => setTimeout(() => done(new Response('{}', { status: 503 })), 240));
    return new Promise((_, fail) => init.signal.addEventListener('abort', () => fail(new Error('aborted'))));
  }) as any;
  try {
    const t = { tenant: 't', queries: { a: { entity: 'learner', kind: 'list' }, b: { entity: 'session', kind: 'list' } }, commands: {} } as any;
    const a = createRecordsApi(t, ['manager'], '', 'tok', { liveWaitMs: 300 });
    const start = Date.now();
    assert.equal(await a.liveMenu(), null);
    const took = Date.now() - start;
    assert.equal(asked, 2, 'the second entity was asked');
    assert.ok(took < 450, `OVERLAY MENU READ GETS THE TIME LEFT: ${took} ms`);
  } finally {
    globalThis.fetch = real;
  }
});

test('a late read for a page already left keeps the page shown mounted; another page, tenant or person waits (#417, G-PCL-17)', async () => {
  const { liveShown } = await import('../../runtime/src/overlay-live.ts');
  const api = {};
  const other = {};
  const doc = (page: string, tenant = 'oakridge-tutoring') => ({ kind: 'screen', page, tenant }) as unknown as ScreenDoc;
  const call1 = doc('page.call');
  const sessions = doc('page.sessions');
  const call2 = doc('page.call'); // the call page's document again, on coming back to it
  const out = (d: ScreenDoc) => ({ ...d, applied: true }) as unknown as ScreenDoc;
  const read = (src: ScreenDoc, by: unknown = api) => ({ src, api: by, out: out(src) });
  const [c1, s] = [read(call1), read(sessions)];
  assert.equal(liveShown([c1], call1, api), c1.out, 'the read for this document');
  assert.equal(liveShown([s], call2, api), null, 'ANOTHER PAGE IS SHOWN WHILE THIS ONE WAITS');
  assert.equal(liveShown([c1, s], call2, api), c1.out, 'THE PAGE SHOWN WAITS FOR A READ OF THE PAGE LEFT');
  assert.equal(liveShown([c1], call2, api), c1.out, 'the same page again keeps the one shown');
  const c2 = read(call2);
  assert.equal(liveShown([c1, s, c2], call2, api), c2.out, 'its own read once it is there');
  assert.equal(liveShown([read(doc('page.call', 'another-tenant'))], call2, api), null, "ANOTHER TENANT'S PAGE IS SHOWN");
  assert.equal(liveShown([read(call1, other)], call2, api), null, "ANOTHER PERSON'S PAGE IS SHOWN");
  // a new token with the same roles reads the same document: the same object meets another records API
  assert.equal(liveShown([read(call1, other)], call1, api), null, "ANOTHER PERSON'S READ OF THIS DOCUMENT IS SHOWN");
  assert.equal(liveShown([], call2, null), call2, 'no records API: the page as compiled');
});
