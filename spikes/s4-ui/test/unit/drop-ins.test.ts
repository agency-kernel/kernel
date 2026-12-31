// The drop-ins block (f-permanences): props, what it shows, a role that may not read the drop-ins query gets neither
// the block nor its menu item, the records API's request to the kernel's drop-in module, the mock API, the validator.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { createMockApi, createRecordsApi, dropInOf, type DropIn } from '@s4/runtime';
import { placesOf, shown, SHOWN_MAX, timesFor } from '../../web/src/blocks/drop-ins/logic.ts';
import { bundleFor, core } from './helpers.ts';

const web = core.clients.find((c) => c.id === 'web-1')!;
const d = (id: string, places: number | null = 3): DropIn => ({ id, title: `Drop in ${id}`, audience: 'tutors', starts_at: '2027-01-02T14:00:00Z', ends_at: '2027-01-02T15:00:00Z', time_zone: 'Europe/Paris', places });

test('props: a query is required; a title may be given; nothing else is taken', () => {
  const P = BLOCK_PROPS['drop-ins@1'];
  assert.ok(P.safeParse({ query: 'q.drop_ins' }).success);
  assert.ok(P.safeParse({ query: 'q.drop_ins', title: { t: 'x' } }).success);
  assert.equal(P.safeParse({}).success, false);
  assert.equal(P.safeParse({ query: 'q.drop_ins', max: 3 }).success, false);
});

test('what shows: those under way, as served and capped, the next one once, and empty only with neither', () => {
  assert.deepEqual(shown({ current: [], next: null }), { now: [], next: null, empty: true });
  const s = shown({ current: [d('a'), d('b')], next: d('c') });
  assert.deepEqual([s.now.map((x) => x.id), s.next?.id, s.empty], [['a', 'b'], 'c', false]);
  assert.equal(shown({ current: [d('a')], next: d('a') }).next, null, 'a next one also under way is not shown twice');
  assert.equal(shown({ current: [], next: d('c') }).empty, false, 'only a next one: not empty');
  assert.equal(shown({ current: Array.from({ length: SHOWN_MAX + 5 }, (_, i) => d(String(i))), next: null }).now.length, SHOWN_MAX);
  assert.equal(placesOf(d('a', 4)), 4);
  assert.equal(placesOf(d('a', null)), null, 'no cap: no places shown');
  assert.equal(placesOf(d('a', 0)), null);
});

test('a served drop-in reads with a missing or mistyped field as none', () => {
  assert.deepEqual(dropInOf({ id: 'x', title: 7, places: '3' }), { id: 'x', title: '', audience: null, starts_at: '', ends_at: '', time_zone: null, places: null });
});

test('the page and its menu item reach a role that may read the drop-ins query; a role that may not gets neither', () => {
  const { bundle, errors } = bundleFor('oakridge-tutoring');
  assert.deepEqual(errors, []);
  const doc = (roles: string[], route: string) => compileScreen(bundle, { roles, size: 'expanded', client: web, locale: 'fr', route }).doc as any;
  const tutor = doc(['tutor'], 'page.drop_ins');
  assert.ok(JSON.stringify(tutor.root).includes('"block":"drop-ins@1"'));
  assert.equal(tutor.strings['drop_ins.now'], 'En cours');
  assert.ok(JSON.stringify(doc(['tutor'], 'page.sessions')).includes('page.drop_ins'), 'the tutor\'s menu links the page');
  for (const roles of [['manager'], ['coordinator']]) {
    assert.ok(!JSON.stringify(doc(roles, 'page.drop_ins')).includes('q.drop_ins'), `${roles}: no block`);
    assert.ok(!JSON.stringify(doc(roles, 'page.sessions')).includes('page.drop_ins'), `${roles}: no menu item`);
  }
});

test('records API: reads GET /v1/drop-ins, refuses an undeclared or denied query without asking', async () => {
  const calls: string[] = [];
  const answer = { current: [{ ...d('a'), places: 3 }], next: { ...d('b'), places: null } };
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string) => {
    calls.push(url);
    return new Response(JSON.stringify(answer), { status: 200, headers: { 'content-type': 'application/json' } });
  }) as typeof fetch;
  try {
    const role = (queries: string[]) => ({ queries, commands: [], attributes: { capabilities: [] } });
    const tenant: any = { queries: { 'q.drop_ins': { entity: 'drop_in', kind: 'drop_ins', fields: [] }, 'q.list': { entity: 'learner', fields: ['id'] } }, cedar: { roles: { a: role(['q.drop_ins', 'q.list']), b: role([]) } } };
    const r: any = await createRecordsApi(tenant, ['a'], '', 'tok').dropIns('q.drop_ins');
    assert.deepEqual(calls, ['/v1/drop-ins']);
    assert.deepEqual([r.current.map((x: DropIn) => [x.id, x.places]), r.next.id, r.next.places], [[['a', 3]], 'b', null]);
    assert.equal(((await createRecordsApi(tenant, ['a'], '', 'tok').dropIns('q.list')) as any).error.code, 'access.query_denied', 'not a query of kind drop_ins');
    assert.equal(((await createRecordsApi(tenant, ['b'], '', 'tok').dropIns('q.drop_ins')) as any).error?.code, 'access.query_denied', 'A ROLE CEDAR DOES NOT ALLOW READS THE DROP-INS');
    assert.equal(calls.length, 1, 'a refused read sends nothing');
  } finally {
    globalThis.fetch = realFetch;
  }
});

test('mock API: rows under way are current, the first other one is next; a denied role reads nothing', async () => {
  const role = (queries: string[]) => ({ queries, commands: [], attributes: { capabilities: [] } });
  const data: any = { tenant: 't', commands: [], cedar: { roles: { a: role(['q.drop_ins']), b: role([]) } }, rows: { 'q.drop_ins': [{ ...d('a'), under_way: true }, d('b'), d('c')] } };
  const r: any = await createMockApi(data, ['a']).dropIns('q.drop_ins');
  assert.deepEqual([r.current.map((x: DropIn) => x.id), r.next.id], [['a'], 'b']);
  assert.equal(((await createMockApi(data, ['b']).dropIns('q.drop_ins')) as any).error.code, 'access.query_denied');
});

test('validator: a drop-ins query takes no fields, and the block reads only a query of kind drop_ins', () => {
  const bad = bundleFor('oakridge-tutoring', (f: any) => (f.tenant.queries['q.drop_ins'].fields = ['id']));
  assert.deepEqual(bad.errors.map((e) => e.code), ['ui.query.unknown_field']);
  const wrong = bundleFor('oakridge-tutoring', (f: any) => (f.pages['page.drop_ins'].layout.children[0].props.query = 'q.inbox'));
  assert.ok(wrong.errors.some((e) => e.code === 'ui.query.wrong_kind' && e.params.kind === 'drop_ins'), 'THE DROP-INS BLOCK READS A QUERY OF ANOTHER KIND');
});

test('times: the agency\'s zone the session names, with the reader\'s own beside it; the switch off: the reader\'s alone', () => {
  const words = '{time} your time';
  assert.deepEqual(timesFor(d('a'), {}, words), { agency: 'Europe/Paris', yourTime: words }, 'THE SESSION IS SHOWN IN THE AGENCY\'S ZONE');
  assert.deepEqual(timesFor(d('a'), { settings: { time_zone: 'Europe/Paris', dual_time: false } }, words), {});
  assert.deepEqual(timesFor({ ...d('a'), time_zone: null }, {}, words), {}, 'no zone anywhere: the reader\'s time');
  assert.deepEqual(timesFor({ ...d('a'), time_zone: null }, { settings: { time_zone: 'Europe/Rome' }, strings: { 'runtime.your_time': words } }, words), { agency: 'Europe/Rome', yourTime: words });
});
