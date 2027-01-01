// The people directory (a query of kind `directory`; kernel#36 serves it as a records list): the session create form's
// tutor and learner pickers, and the staff directory page. A build reads the server's route; these tests inject the
// fixture's answer (test/people-fixture.ts). The UI shows only what the answer holds (no total, no hidden count) and
// every refusal reads the same.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { createRecordsApi, DIRECTORY_REFUSED, pageOf, peopleDirectory, readWindow, routeTransport, spanDays, wallOf } from '@s4/runtime';
import { fixtureTransport, PEOPLE_ENTITY } from '../people-fixture.ts';
import { addDirectoryPage, DIRECTORY_PAGE_ID } from '../directory.ts';
import { addSessionCreate, DIRECTORY_QUERIES } from '../session-create.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
/** Directory reads as the tutor and learner queries make them. */
const TUTORS = { entity: PEOPLE_ENTITY, filters: { kind: 'tutor', status: 'active' }, sort: 'display_name' };
const LEARNERS = { ...TUTORS, filters: { kind: 'learner', status: 'active' } };
const client = core.clients.find((c) => c.id === 'web-1')!;
const compile = (bundle: any, roles: string[], route: string) => compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route }).doc as any;
const blocks = (doc: any) => {
  const out: Record<string, any> = {};
  const visit = (v: any) => {
    if (Array.isArray(v)) return v.forEach(visit);
    if (!v || typeof v !== 'object') return;
    if (v.type === 'block') out[v.id] = v;
    Object.values(v).forEach(visit);
  };
  visit(doc.root);
  return out;
};
test('the create forms pick the tutor and the learner from the directory, one query per kind', () => {
  const { bundle, errors } = bundleFor(TENANT, (f) => addSessionCreate(f));
  assert.deepEqual(errors, []);
  const b = blocks(compile(bundle, ['coordinator'], 'page.sessions'));
  for (const form of ['session_form', 'new_series_form']) {
    assert.deepEqual(b[form].props.sources.provider_id, { query: DIRECTORY_QUERIES.tutor, value: 'id', label: 'display_name' }, form);
    assert.deepEqual(b[form].props.sources.beneficiary_id, { query: DIRECTORY_QUERIES.learner, value: 'id', label: 'display_name' }, form);
  }
  assert.equal(b.session_form.props.sources.period_id, undefined, 'a single session has no period');
  // G17: the series picks its period from the records list of periods (served on the records edge, so it compiles)
  assert.deepEqual(b.new_series_form.props.sources.period_id, { query: 'q.periods.list', value: 'id', label: 'name' });
});

test('a role Cedar does not let read the directory gets the form without the people pickers, and no directory query', () => {
  const { bundle } = bundleFor(TENANT, (f) => {
    addSessionCreate(f);
    const r = f.cedar.roles.coordinator;
    r.queries = r.queries.filter((q: string) => !q.startsWith('q.people.'));
  });
  const doc = compile(bundle, ['coordinator'], 'page.sessions');
  const b = blocks(doc);
  assert.ok(b.session_form);
  assert.equal(b.session_form.props.sources.provider_id, undefined);
  assert.equal(b.session_form.props.sources.beneficiary_id, undefined);
  assert.ok(!JSON.stringify(doc).includes('q.people.'));
});

test('the staff directory page reaches whom may read the staff directory, with its strings; nobody else sees it or a link to it', () => {
  const { bundle, errors } = bundleFor(TENANT, (f) => addDirectoryPage(f, ['coordinator']));
  assert.deepEqual(errors, []);
  const doc = compile(bundle, ['coordinator'], DIRECTORY_PAGE_ID);
  const b = blocks(doc);
  assert.equal(b.staff.block, 'directory@1');
  assert.equal(b.staff.props.query, DIRECTORY_QUERIES.staff);
  assert.equal(doc.strings['reason.directory.unavailable'], 'This list cannot be shown.');
  for (const k of ['directory.search', 'directory.kind.staff', 'picker.more', 'picker.none']) assert.ok(doc.strings[k], k);
  assert.ok(doc.nav.items.some((i: any) => i.route === DIRECTORY_PAGE_ID));
  const tutor = compile(bundle, ['tutor'], 'page.sessions');
  assert.ok(!tutor.nav.items.some((i: any) => i.route === DIRECTORY_PAGE_ID), 'no link for a role without the query');
  assert.ok(!JSON.stringify(compile(bundle, ['tutor'], DIRECTORY_PAGE_ID)).includes('q.people.'));
});

test('the validator keeps directory queries to a person\'s columns and the page\'s kind, and the block to directory queries', () => {
  const errs = (m: (f: any) => void) => bundleFor(TENANT, (f) => (addDirectoryPage(f), m(f))).errors;
  assert.ok(errs((f) => f.tenant.queries[DIRECTORY_QUERIES.staff].fields.push('email')).some((e) => e.code === 'ui.query.unknown_field' && e.params.field === 'email'));
  assert.ok(errs((f) => (f.tenant.queries[DIRECTORY_QUERIES.staff].args.site_id = 'x')).some((e) => e.code === 'ui.query.not_filterable' && e.params.field === 'site_id'));
  assert.ok(errs((f) => (f.tenant.queries[DIRECTORY_QUERIES.staff].args.q = 'x')).some((e) => e.code === 'ui.query.not_filterable' && e.params.field === 'q'));
  // inside the list's contract: a filter and a sort it offers, from a list the server serves
  assert.ok(errs((f) => (f.tenant.queries[DIRECTORY_QUERIES.staff].args['f.first_name'] = 'x')).some((e) => e.code === 'ui.query.not_filterable' && e.params.field === 'first_name'));
  assert.ok(errs((f) => (f.tenant.queries[DIRECTORY_QUERIES.staff].args.sort = 'status')).some((e) => e.code === 'ui.query.not_sortable' && e.params.field === 'status'));
  assert.ok(errs((f) => (f.tenant.queries[DIRECTORY_QUERIES.staff].entity = 'nobody_list')).some((e) => e.code === 'ui.query.entity_not_served' && e.params.entity === 'nobody_list'));
  assert.ok(errs((f) => (f.pages[DIRECTORY_PAGE_ID].layout.children[0].props.query = 'q.learners.list')).some((e) => e.code === 'ui.query.wrong_kind'));
});

test('the directory block lists a query that declares a person\'s id and name', () => {
  const errs = (fields: string[]) => bundleFor(TENANT, (f) => (addDirectoryPage(f), (f.tenant.queries[DIRECTORY_QUERIES.staff].fields = fields))).errors.filter((e) => e.code === 'ui.query.missing_field');
  assert.deepEqual(errs(['id', 'display_name']), []);
  assert.deepEqual(errs(['id', 'kind', 'site']).map((e) => e.params.field), ['display_name']);
  assert.deepEqual(errs(['display_name']).map((e) => e.params.field), ['id']);
  assert.deepEqual(errs(['kind']).map((e) => [e.params.query, e.params.field]), [[DIRECTORY_QUERIES.staff, 'id'], [DIRECTORY_QUERIES.staff, 'display_name']]);
});

test('a source\'s columns are columns of its query', () => {
  const formOf = (f: any) => f.pages['page.sessions'].layout.children.find((n: any) => n.id === 'creator').children[0].tabs[0].children[0];
  const errs = (m: (f: any) => void) => bundleFor(TENANT, (f) => (addSessionCreate(f), m(f))).errors;
  assert.deepEqual(errs(() => {}), []);
  assert.ok(errs((f) => (formOf(f).props.sources.site_id.label = 'title')).some((e) => e.code === 'ui.ref.unknown_field' && e.params.field === 'title'));
  assert.ok(errs((f) => (formOf(f).props.sources.provider_id.value = 'email')).some((e) => e.code === 'ui.ref.unknown_field' && e.params.field === 'email'));
});

test('a form\'s sources load lazily only inside a drawer; on the page they count with the page\'s queries', () => {
  const qs = ['q.learners.list', 'q.cohorts.list', 'q.sessions.list', 'q.report_sections.list', 'q.learners.kpis'];
  const form = { type: 'block', id: 'f', block: 'route-form@1', props: { call: 'occurrences.create', sources: { site_id: { query: 'q.org_units.list', value: 'id', label: 'name' }, classroom_id: { query: 'q.classrooms.list', value: 'id', label: 'name' } } } };
  const pageWith = (inDrawer: boolean) => (f: any) => {
    addSessionCreate(f);
    const known = qs.filter((q) => q in f.tenant.queries);
    assert.equal(known.length, 5, 'five page queries');
    const child = inDrawer ? { type: 'region', id: 'd', label: 'x', drawer: { open_on: 'new', close: { route: 'page.budget' } }, children: [form] } : form;
    f.pages['page.budget'] = { format: 'ui/1', id: 'page.budget', route: '/budget', title: 'x', data: Object.fromEntries(known.map((q, i) => [`d${i}`, { query: q }])), layout: { type: 'stack', id: 'root', children: [child] } };
  };
  const limit = (m: (f: any) => void) => bundleFor(TENANT, m).errors.filter((e) => e.code === 'ui.limit.queries' && e.params.page === 'page.budget');
  assert.deepEqual(limit(pageWith(true)), [], 'in a drawer: 5 page queries');
  assert.deepEqual(limit(pageWith(false)).map((e) => e.params.count), ['7'], 'on the page: 5 + 2 sources');
});

/** The records API over the tenant's directory queries, `roles` granted them; the fixture injected unless `route`. */
function recordsApi(roles: string[], opts: { route?: boolean; grant?: string[]; mutate?: (f: any) => void } = {}) {
  const { bundle } = bundleFor(TENANT, (f) => (addDirectoryPage(f, opts.grant ?? roles), opts.mutate?.(f)));
  const t = { tenant: TENANT, commands: bundle.files.tenant.commands, cedar: bundle.files.cedar, queries: bundle.files.tenant.queries };
  return createRecordsApi(t, roles, 'http://api.test', 't', opts.route ? {} : { directoryTransport: fixtureTransport });
}
/** Runs `fn` with `fetch` answering `answer` and recording every URL asked. */
async function withFetch<T>(answer: (u: string) => Response, fn: (sent: string[]) => Promise<T>): Promise<T> {
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), answer(String(u)))) as any;
  try {
    return await fn(sent);
  } finally {
    globalThis.fetch = real;
  }
}
const ok = (body: unknown) => new Response(JSON.stringify(body), { status: 200 });

test('the made-up directory finds a person by the full name, in either order, as the server does', async () => {
  const names = async (q: string) => ((await peopleDirectory('', '', { ...TUTORS, q, limit: 20 }, fixtureTransport)) as any).page.items.map((r: any) => r.display_name);
  assert.deepEqual(await names('Bram Sample'), ['Bram Sample'], 'A FULL NAME FINDS NOBODY');
  assert.deepEqual(await names('sample  bram'), ['Bram Sample']);
  assert.deepEqual(await names('Bram Example'), []);
});

test('the adapter keeps only the people on the page and whether another follows: no total, no hidden count', async () => {
  const r = await peopleDirectory('', '', { ...LEARNERS, q: 'learner', limit: 2 }, fixtureTransport);
  assert.ok(r.ok);
  assert.deepEqual(Object.keys(r.page).sort(), ['items', 'more']);
  assert.deepEqual(r.page.items.map((x) => x.display_name), ['Finn Learner', 'Gia Learner']);
  assert.equal(r.page.more, true);
  const rest = await peopleDirectory('', '', { ...LEARNERS, q: 'LEARNER', offset: 2, limit: 2 }, fixtureTransport);
  assert.ok(rest.ok && rest.page.items.length === 1 && rest.page.more === false);
  // the query's filters: the archived tutor is never offered
  const tutors = await peopleDirectory('', '', TUTORS, fixtureTransport);
  assert.ok(tutors.ok);
  assert.deepEqual(tutors.page.items.map((x) => x.display_name), ['Ada Example', 'Bram Sample', 'Cleo Placeholder']);
  assert.deepEqual(tutors.page.items[0], { id: '00000000-0000-4000-8000-00000000a001', display_name: 'Ada Example', kind: 'tutor', site: 'North site' });
  // the raw answer carries a total (counting hidden people) and a hidden count; none survives
  const raw: any = await fixtureTransport('', '', TUTORS);
  assert.ok(raw.hidden > 0 && raw.total > raw.items.length);
  const page = pageOf(raw, 20);
  assert.ok(!JSON.stringify(page).includes('hidden') && !('total' in page));
  // malformed people are dropped, unknown keys too; a name is built from first and last name when none is given
  assert.deepEqual(pageOf({ items: [{ id: 'a', first_name: 'A', last_name: 'B', kind: 'staff', site_label: null, site_id: 's', status: 'active', _can: { edit: true } }, { id: 'b' }, null], total: 3 }, 20).items, [{ id: 'a', display_name: 'A B', kind: 'staff', site: null }]);
});

test('whether another page follows comes from one row more than the page, never from a total', async () => {
  // the read asks for limit + 1
  await withFetch(() => ok({ items: [] }), async (sent) => {
    await peopleDirectory('http://api.test', 't', { ...TUTORS, limit: 2 }, routeTransport);
    assert.match(sent[0], /[?&]limit=3(&|$)/);
  });
  const rows = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `p${i}`, display_name: `P ${i}` }));
  // a total that counts hidden rows, or none at all, changes nothing
  for (const total of [99, undefined, Number.NaN, 0]) {
    assert.deepEqual(pageOf({ items: rows(2), total }, 2), { items: rows(2).map((x) => ({ ...x, kind: '', site: null })), more: false }, `total ${total}`);
    const three = pageOf({ items: rows(3), total }, 2);
    assert.equal(three.more, true, `total ${total}`);
    assert.equal(three.items.length, 2, 'the extra row is not shown');
  }
});

test('a build reads the server\'s route: with no transport injected, the records API asks /v1/records/<entity>', async () => {
  const api = recordsApi(['coordinator'], { route: true });
  await withFetch(() => ok({ items: [{ id: 'x', display_name: 'X Y', kind: 'tutor', site_label: 'North site' }] }), async (sent) => {
    const r = await api.query(DIRECTORY_QUERIES.tutor, { q: ' ad ', limit: '20' });
    assert.deepEqual(r.rows.map((x) => x.display_name), ['X Y']);
    assert.deepEqual(sent, [`http://api.test/v1/records/${PEOPLE_ENTITY}?q=ad&f.kind=tutor&f.status=active&sort=display_name&offset=0&limit=21`]);
  });
});

test('every refusal of the directory reads the same: not allowed, unknown, hidden, unreachable', async () => {
  const answers: Array<() => Response> = [() => new Response('{"code":"access.forbidden"}', { status: 403 }), () => new Response('{"code":"record.not_found"}', { status: 404 }), () => new Response('x', { status: 500 })];
  for (const a of answers) await withFetch(a, async () => assert.deepEqual(await peopleDirectory('http://api.test', 't', { ...TUTORS, q: 'a' }, routeTransport), { ok: false, error: DIRECTORY_REFUSED }));
  const offline = () => {
    throw new Error('offline');
  };
  await withFetch(offline, async () => assert.deepEqual(await peopleDirectory('http://api.test', 't', TUTORS, routeTransport), { ok: false, error: DIRECTORY_REFUSED }));
  // Cedar's no, through the records API, is the same refusal; so is a list the fixture does not hold
  assert.deepEqual(await recordsApi(['coordinator'], { grant: [] }).query(DIRECTORY_QUERIES.staff, { q: '' }), { rows: [], can: {}, error: DIRECTORY_REFUSED });
  assert.deepEqual(await peopleDirectory('', '', { ...TUTORS, entity: 'somebody_else' }, fixtureTransport), { ok: false, error: DIRECTORY_REFUSED });
});

test('the records API reads the directory through its transport, the query\'s filters winning over the reader\'s', async () => {
  const r = await recordsApi(['coordinator']).query(DIRECTORY_QUERIES.tutor, { q: '', 'f.kind': 'staff', 'f.status': 'archived', sort: '-display_name', limit: '2' });
  assert.equal(r.error, undefined);
  assert.deepEqual(r.rows.map((x) => x.display_name), ['Ada Example', 'Bram Sample']);
  assert.equal(r.more, true);
  assert.equal(r.total, undefined, 'no count');
});

test('a person reaches a block only with the columns the query declares', async () => {
  const api = recordsApi(['coordinator'], { mutate: (f) => (f.tenant.queries[DIRECTORY_QUERIES.staff].fields = ['id', 'display_name']) });
  const r = await api.query(DIRECTORY_QUERIES.staff, {});
  assert.deepEqual(r.rows, [
    { id: '00000000-0000-4000-8000-00000000d001', display_name: 'Dev Fictional', can: {} },
    { id: '00000000-0000-4000-8000-00000000d002', display_name: 'Edda Test', can: {} },
  ]);
});

test('an item past midnight covers each wall day it runs into, within the window', () => {
  const w = (day: string, time: string) => ({ day, time });
  assert.deepEqual(spanDays(w('2027-03-16', '22:00'), w('2027-03-17', '01:30'), '2027-03-01', '2027-03-31'), ['2027-03-16', '2027-03-17']);
  assert.deepEqual(spanDays(w('2027-03-16', '22:00'), w('2027-03-19', '08:00'), '2027-03-01', '2027-03-31'), ['2027-03-16', '2027-03-17', '2027-03-18', '2027-03-19']);
  // until midnight: the day before only
  assert.deepEqual(spanDays(w('2027-03-16', '22:00'), w('2027-03-17', '00:00'), '2027-03-01', '2027-03-31'), ['2027-03-16']);
  // same day, no end, an end before the start
  assert.deepEqual(spanDays(w('2027-03-16', '10:00'), w('2027-03-16', '11:00'), '2027-03-01', '2027-03-31'), ['2027-03-16']);
  assert.deepEqual(spanDays(w('2027-03-16', '10:00'), null, '2027-03-01', '2027-03-31'), ['2027-03-16']);
  assert.deepEqual(spanDays(w('2027-03-16', '10:00'), w('2027-03-15', '11:00'), '2027-03-01', '2027-03-31'), ['2027-03-16']);
  // clipped to the window: starts before it, ends after it
  assert.deepEqual(spanDays(w('2027-02-28', '23:00'), w('2027-03-01', '02:00'), '2027-03-01', '2027-03-07'), ['2027-03-01']);
  assert.deepEqual(spanDays(w('2027-03-07', '23:00'), w('2027-03-08', '02:00'), '2027-03-01', '2027-03-07'), ['2027-03-07']);
  assert.deepEqual(spanDays(w('2027-01-01', '00:00'), w('2028-01-01', '00:00'), '2027-03-01', '2027-03-03'), ['2027-03-01', '2027-03-02', '2027-03-03']);
});

test('the calendar reads from two days before its window: an item that starts the evening before is fetched', () => {
  assert.deepEqual(readWindow('2027-03-15', '2027-03-21'), { from: '2027-03-13T00:00:00.000Z', to: '2027-03-23T00:00:00.000Z' });
  // Sunday 23:30 in Auckland (UTC+13) before a week starting Monday is Sunday 10:30 UTC: inside the read
  const late = Date.parse('2027-03-14T10:30:00Z');
  const { from, to } = readWindow('2027-03-15', '2027-03-21');
  assert.ok(late >= Date.parse(from) && late <= Date.parse(to));
  // a Saturday 20:00 start in Paris, running into the week, too
  assert.ok(Date.parse('2027-03-13T19:00:00Z') >= Date.parse(from));
});

test('an end at midnight closes the day before; one past it opens the next day', () => {
  const w = (day: string, time: string) => ({ day, time });
  assert.deepEqual(spanDays(w('2027-03-16', '22:00'), w('2027-03-17', '00:00'), '2027-03-01', '2027-03-31'), ['2027-03-16']);
  assert.deepEqual(spanDays(w('2027-03-16', '22:00'), w('2027-03-17', '00:01'), '2027-03-01', '2027-03-31'), ['2027-03-16', '2027-03-17']);
  // midnight to midnight is one day
  assert.deepEqual(spanDays(w('2027-03-16', '00:00'), w('2027-03-17', '00:00'), '2027-03-01', '2027-03-31'), ['2027-03-16']);
});

test('across the DST night (27 to 28 March 2027, Paris) an item covers both wall days', () => {
  // 23:30 CET on the 27th to 03:30 CEST on the 28th: the clocks jump from 02:00 to 03:00 in between
  const start = wallOf('2027-03-27T22:30:00Z', 'Europe/Paris')!;
  const end = wallOf('2027-03-28T01:30:00Z', 'Europe/Paris')!;
  assert.deepEqual([start, end], [{ day: '2027-03-27', time: '23:30' }, { day: '2027-03-28', time: '03:30' }]);
  assert.deepEqual(spanDays(start, end, '2027-03-22', '2027-03-28'), ['2027-03-27', '2027-03-28']);
  // and back in autumn (30 to 31 October 2027): 23:30 CEST to 01:30 CET
  const s2 = wallOf('2027-10-30T21:30:00Z', 'Europe/Paris')!;
  const e2 = wallOf('2027-10-31T00:30:00Z', 'Europe/Paris')!;
  assert.deepEqual(spanDays(s2, e2, '2027-10-25', '2027-10-31'), ['2027-10-30', '2027-10-31']);
});
