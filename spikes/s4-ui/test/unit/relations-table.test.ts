// A child table narrowed to the page's record (G81): on a record page, a table lists the rows related to the record by a
// field of the record itself (a person's pairs by their `actor_id`, a session's other report sections by the section's
// `occurrence_id`), not by the route's `params.id`. The table names it in `filter_from` (`<data>.<field>`, a page data
// entry reading one record); the validator refuses a binding that reads nothing, the access walk drops the table for a
// reader who may not read the record, and the renderer sends the value as an equality filter of the list (which still
// runs under the reader's view) and asks nothing while the value is empty: never the list unfiltered.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { createMockApi, createRecordsApi, narrowArgs } from '@s4/runtime';
import { REPEAT_ITEM, SCOPE_ROOTS } from '@s4/schema';
import { bindingArgs, bindingResult } from '@s4/runtime/host';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;
const SIBLINGS = 'siblings';

/** The report page reads its section as the page's record (`section`) and lists the session's other report sections
 *  by the section's `occurrence_id` (a field of the record, not the route's id). */
function addSiblings(files: any) {
  const page = files.pages['page.report'];
  page.data = { ...(page.data ?? {}), section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
  // the page reads one more query (the record): the history tab makes room under the page's query budget
  page.layout.children[0].tabs = page.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
  const details = page.layout.children[0].tabs[0].children;
  details.push({
    type: 'block',
    id: SIBLINGS,
    block: 'table@2',
    props: { query: 'q.report_sections.list', filter_from: { occurrence_id: 'section.occurrence_id' }, columns: ['role', 'status'] },
  });
  return files;
}
const pageOf = (files: any) => files.pages['page.report'];
const tableOf = (files: any) => pageOf(files).layout.children[0].tabs[0].children.find((n: any) => n.id === SIBLINGS);
const errorsOf = (mutate: (files: any) => void) => bundleFor(TENANT, (f) => (addSiblings(f), mutate(f))).errors;
/** Asserts that `mutate` (on top of the siblings table) is refused with `code`, its params including `has`, saying `why`. */
function refused(mutate: (files: any) => void, code: string, has: Record<string, string>, why: string) {
  const errs = errorsOf(mutate);
  const hit = errs.some((e) => e.code === code && Object.entries(has).every(([k, v]) => e.params[k] === v));
  assert.ok(hit, `${why}: expected ${code} ${JSON.stringify(has)}, got ${JSON.stringify(errs)}`);
}
const docFor = (roles: string[], mutate: (files: any) => void = () => {}) =>
  compileScreen(bundleFor(TENANT, (f) => (addSiblings(f), mutate(f))).bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.report' }).doc as any;
const find = (doc: any, id: string): any => {
  let hit: any = null;
  const visit = (x: any) => {
    if (hit || !x || typeof x !== 'object') return;
    if (Array.isArray(x)) return x.forEach(visit);
    if (x.type === 'block' && x.id === id) hit = x;
    Object.values(x).forEach(visit);
  };
  visit(doc.root);
  return hit;
};

test('a table narrowed to a field of the page record is valid, and the compiled page reads that record', () => {
  assert.deepEqual(errorsOf(() => {}), [], 'the siblings table on the report page is clean');
  const doc = docFor(['coordinator']);
  assert.deepEqual(find(doc, SIBLINGS)?.props.filter_from, { occurrence_id: 'section.occurrence_id' }, 'the compiled table keeps what narrows it');
  // no block shows the record itself (source: section): the binding alone keeps the data entry, which the page reads
  assert.deepEqual(doc.data.section, { query: 'q.report_section.one', args: { id: 'params.id' } }, 'the page record the table reads is sent with the page');
});

test('the validator refuses a filter_from that reads nothing on the page record', () => {
  refused((f) => (tableOf(f).props.filter_from.occurrence_id = 'nope.occurrence_id'), 'ui.ref.unknown_source', { source: 'nope' }, 'a binding to a data entry the page does not have');
  refused((f) => (tableOf(f).props.filter_from.occurrence_id = 'section.no_such_field'), 'ui.ref.unknown_field', { field: 'section.no_such_field' }, 'a binding to a field the record query does not return');
  refused((f) => (pageOf(f).data.section = { query: 'q.report_sections.list' }), 'ui.binding.not_a_record', { source: 'section' }, 'a binding to a data entry that reads a list, not one record');
  refused((f) => (tableOf(f).props.filter_from = { summary: 'section.occurrence_id' }), 'ui.query.not_filterable', { field: 'summary' }, 'a filter_from key the list does not filter by');
  refused((f) => (tableOf(f).props.filter_from.occurrence_id = 'row.occurrence_id'), 'ui.binding.no_row', { field: 'occurrence_id' }, 'a binding to the row of the list itself');
  refused((f) => (tableOf(f).props.filter_from.occurrence_id = 'params.session'), 'ui.binding.unknown_param', { param: 'session' }, 'a binding to a route parameter the page does not declare');
  refused((f) => (tableOf(f).props.query = 'q.report_section.one'), 'ui.table.filter_from_needs_list', { node: SIBLINGS }, 'a filter_from on a query that is not a list');
  refused((f) => (pageOf(f).data.params = { query: 'q.report_section.one', args: { id: 'params.id' } }), 'ui.page.data_reserved_name', { source: 'params' }, 'a page data entry named like a scope root');
  // a form's values read the page record the same way
  refused(
    (f) => pageOf(f).layout.children[1].children[0].props && (pageOf(f).layout.children[1].children[0].props.values = { summary: 'section.no_such_field' }),
    'ui.ref.unknown_field',
    { field: 'section.no_such_field' },
    'a form value reading a field the record query does not return',
  );
});

test('the access walk drops the table for a reader who may not read the page record, never sending it unnarrowed', () => {
  // coordinators may read the record: they get the table and the record it reads
  assert.ok(find(docFor(['coordinator']), SIBLINGS), 'a reader of the record gets the table');
  // without the record query, the binding reads nothing: the table goes (essential), and so does the record
  const denied = docFor(['coordinator'], (f) => (f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== 'q.report_section.one')));
  assert.equal(find(denied, SIBLINGS), null, 'a reader denied the page record gets no table narrowed by it');
  assert.equal(denied.data.section, undefined, 'nor the record');
  // a field the record query stops returning: the walk denies the binding
  const gone = docFor(['coordinator'], (f) => (f.tenant.queries['q.report_section.one'].fields = f.tenant.queries['q.report_section.one'].fields.filter((x: string) => x !== 'occurrence_id')));
  assert.equal(find(gone, SIBLINGS), null, 'a binding to a field the record does not return denies the table');
  // a data entry reading a list is not the page's record (its first row is any row): the walk denies the binding
  const list = docFor(['coordinator'], (f) => (pageOf(f).data.section = { query: 'q.report_sections.list' }));
  assert.equal(find(list, SIBLINGS), null, 'a binding to a data entry reading a list denies the table');
});

test('the renderer narrows the list by the record value and asks nothing while it is empty', async () => {
  const fixed = { 'f.status': '"draft"' };
  const props = { query: 'q.report_sections.list', args: fixed, filter_from: { occurrence_id: 'section.occurrence_id' } };
  const ctx = (section: unknown) => ({ scope: { params: { id: 's1' }, section } }) as any;
  assert.deepEqual(narrowArgs(props.filter_from, { section: { occurrence_id: 'occ-7' } }), { 'f.occurrence_id': 'occ-7' });
  assert.deepEqual(narrowArgs({ kind: '"tutor"', n: 'x.n' }, { x: { n: 3 } }), { 'f.kind': 'tutor', 'f.n': '3' }, 'literals and numbers narrow too');
  // the record not read yet, read without the field, or with an empty or non-scalar value: no query at all
  for (const section of [undefined, {}, { occurrence_id: '' }, { occurrence_id: null }, { occurrence_id: { id: 'x' } }])
    assert.equal(bindingArgs(props, ctx(section), {}), null, `no query while the record value is ${JSON.stringify(section)}: an empty filter is dropped and the list would come back unfiltered`);
  // a control of the table never replaces the record's value; the fixed args stay
  assert.deepEqual(bindingArgs(props, ctx({ occurrence_id: 'occ-7' }), { 'f.occurrence_id': 'occ-other', q: 'x' }), { 'f.status': 'draft', 'f.occurrence_id': 'occ-7', q: 'x' }, 'a control asking another occurrence still gets the record one');
  // the mock API (preview tenants) reads the same args, and nothing while the value is empty
  const asked: Record<string, string>[] = [];
  const mock = (section: unknown) => ({ ...ctx(section), data: {}, api: { kind: 'mock', query: (_: string, a: Record<string, string>) => (asked.push(a), { rows: [{ id: 'r' }], can: {} }) } }) as any;
  assert.deepEqual(bindingResult(props, mock({})).rows, [], 'the mock API lists nothing while the record value is empty');
  assert.deepEqual(asked, [], 'the mock API is not asked while the record value is empty');
  bindingResult(props, mock({ occurrence_id: 'occ-7' }));
  assert.equal(asked[0]?.['f.occurrence_id'], 'occ-7', 'the mock API is asked with the record value');
  // the records API sends it as an equality filter of the list route, with the reader's token: the server's view applies
  const { bundle } = bundleFor(TENANT, (f) => addSiblings(f));
  const api = createRecordsApi({ ...bundle.files.tenant, cedar: bundle.files.cedar } as any, ['coordinator'], 'http://api.test', 'reader-token');
  const sent: { url: string; auth: string | null }[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: any) => (sent.push({ url, auth: new Headers(init?.headers).get('authorization') }), new Response(JSON.stringify({ items: [], total: 0 }), { status: 200 }))) as any;
  try {
    await api.query('q.report_sections.list', bindingArgs(props, ctx({ occurrence_id: 'occ-7' }))!);
  } finally {
    globalThis.fetch = realFetch;
  }
  const u = new URL(sent[0].url);
  assert.equal(u.pathname, '/v1/records/report_section', 'the list route of the entity');
  assert.equal(u.searchParams.get('f.occurrence_id'), 'occ-7', 'the record value narrows the list');
  assert.equal(sent[0].auth, 'Bearer reader-token', "under the reader's own token");
});

test('a preview (mock) tenant lists only the rows the record value narrows to, never every row', () => {
  const data = {
    tenant: 't',
    commands: [],
    cedar: { roles: { r: { queries: ['q.list'], commands: [], plugins: [], calls: [], attributes: { capabilities: [], org_units: [] } } } },
    rows: { 'q.list': [{ id: 'a', occurrence_id: 'occ-7' }, { id: 'b', occurrence_id: 'occ-9' }, { id: 'c' }] },
  } as any;
  const api = createMockApi(data, ['r']);
  const ids = (args: Record<string, string>) => api.query('q.list', args).rows.map((r) => r.id);
  assert.deepEqual(ids({ 'f.occurrence_id': 'occ-7' }), ['a'], 'the equality filter narrows the mock rows to the record value');
  assert.deepEqual(ids({ 'f.occurrence_id': 'occ-1' }), [], 'a value no row has lists nothing');
  assert.deepEqual(ids({ 'f.missing': 'x' }), [], 'a row without the field does not match');
  assert.deepEqual(ids({}), ['a', 'b', 'c'], 'without a filter the list is whole');
});

test('on a preview (mock) tenant the validator still refuses a filter_from key the list query does not return', () => {
  const mock = (f: any) => delete f.tenant.api;
  refused((f) => (mock(f), (tableOf(f).props.filter_from = { summary: 'section.occurrence_id' })), 'ui.query.not_filterable', { field: 'summary' }, 'a mock tenant filters the rows by a field of the list query');
  const errs = errorsOf((f) => mock(f)).filter((e) => e.code === 'ui.query.not_filterable');
  assert.deepEqual(errs, [], 'a key among the list query fields is filterable on a mock tenant');
});

test('every scope key the renderer adds is reserved: a page data entry named `item` is refused, an `item.` binding reads nothing', () => {
  refused((f) => (pageOf(f).data.item = { query: 'q.report_section.one', args: { id: 'params.id' } }), 'ui.page.data_reserved_name', { source: 'item' }, 'a page data entry named like the repeat item');
  refused((f) => (tableOf(f).props.filter_from.occurrence_id = 'item.occurrence_id'), 'ui.ref.unknown_source', { source: 'item' }, 'a binding to the repeat item outside a repeat');
  assert.ok((SCOPE_ROOTS as readonly string[]).includes(REPEAT_ITEM), 'the repeat item key is a scope root');
});
