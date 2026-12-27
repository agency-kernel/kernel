// k-lazy-query-once (G-PCL-32): the lazy query budget counts each distinct read once. The same query with the same
// args counts once whether a folded block, a picker or a drawer source names it; a list a folded chart already reads in
// its one load (its category names) is not counted again; another args is another read; the limit is unchanged.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pageQueries } from '@s4/compiler';

const page = (...children: unknown[]) => ({ id: 'page.x', layout: { type: 'stack', id: 'root', children } });
const folded = (...children: unknown[]) => ({ type: 'region', id: 'r', collapsible: { collapsed: true }, children });
const chart = (categories?: string) => ({ type: 'block', id: 'c', block: 'chart@1', props: { query: 'q.sessions.count', by: 'site_id', ...(categories ? { categories: { query: categories } } : {}) } });
const filter = (query: string) => ({ type: 'block', id: 'f', block: 'form@2', props: { entity: 'session', layout: [{ fields: [{ field: 'site_id', picker: { query } }] }] }, actions: [] });
const table = (query: string, args?: Record<string, string>, filter_from?: Record<string, string>) => ({ type: 'block', id: `t-${query}`, block: 'table@2', props: { query, ...(args ? { args } : {}), ...(filter_from ? { filter_from } : {}) } });

test('G-PCL-32: a picker over the list a folded chart reads its category names from is not counted again', () => {
  assert.deepEqual(pageQueries(page(folded(chart('q.sites'), filter('q.sites')))), { page: 0, lazy: 1 }, 'A LIST THE CHART READS COUNTS ONCE');
  assert.deepEqual(pageQueries(page(folded(chart('q.sites'), filter('q.groups')))), { page: 0, lazy: 2 }, 'another list counts');
  assert.deepEqual(pageQueries(page(folded(chart(), filter('q.sites')))), { page: 0, lazy: 2 }, 'a chart with no category names reads no list');
});

test('G-PCL-32: a chart’s counts are another read than a list of the same query', () => {
  assert.equal(pageQueries(page(folded(chart('q.sites'), table('q.sessions.count')))).lazy, 2);
});

test('G-PCL-32: the same query with the same args counts once in the lazy budget, other args count again', () => {
  assert.equal(pageQueries(page(folded(table('q.x', { a: '1', b: '2' }), { ...table('q.x', { b: '2', a: '1' }), id: 't2' }))).lazy, 1, 'SAME QUERY SAME ARGS COUNTS ONCE');
  assert.equal(pageQueries(page(folded(table('q.x', { a: '1' }), { ...table('q.x', { a: '2' }), id: 't2' }))).lazy, 2, 'other args, another read');
  assert.equal(pageQueries(page(folded(table('q.x', {}), { ...table('q.x'), id: 't2' }))).lazy, 1, 'no args and {} are the same read');
});

test('G-PCL-32: whatever narrows a folded block’s read makes it another read (filter_from, a layer’s choice)', () => {
  const two = (a: string, b: string) => pageQueries(page(folded(table('q.x', undefined, { occurrence_id: a }), { ...table('q.x', undefined, { occurrence_id: b }), id: 't2' }))).lazy;
  assert.equal(two("'u1'", "'u2'"), 2, 'FILTER_FROM NARROWS THE READ');
  assert.equal(two("'u1'", "'u1'"), 1);
  const narrowed = Array.from({ length: 6 }, (_, i) => ({ ...table('q.sites', undefined, { org_unit_id: `'u${i}'` }), id: `t${i}` }));
  assert.equal(pageQueries(page(folded(chart('q.sites'), ...narrowed))).lazy, 7, 'a chart’s category names are not a narrowed list');
  assert.equal(pageQueries(page(folded(chart('q.sites'), table('q.sites')))).lazy, 2, 'nor a folded table: only a picker over the list is the same read');
});

test('G-PCL-32: the page-load budget is unchanged (each block reference counts there)', () => {
  assert.equal(pageQueries(page(table('q.x'), { ...table('q.x'), id: 't2' })).page, 2);
  assert.equal(pageQueries(page(chart('q.sites'), filter('q.sites'))).page, 1);
});

// orch #171: a folded filter panel's ref field over the list a folded chart reads its category names from
const panel = (kind: string, query: string) => ({ type: 'block', id: `p-${kind}`, block: 'filter-panel@1', props: { targets: ['c'], fields: [{ field: 'site_id', kind, query }] } });

test('G-PCL-32: a filter panel’s ref field or chips over a reference read the list as a picker does', () => {
  assert.equal(pageQueries(page(folded(chart('q.sites'), panel('ref', 'q.sites')))).lazy, 1, 'A FILTER PANEL REF FIELD READS THE CHART’S LIST');
  assert.equal(pageQueries(page(folded(chart('q.sites'), panel('chips', 'q.sites')))).lazy, 1, 'chips over a reference read the same list');
  assert.equal(pageQueries(page(folded(panel('ref', 'q.sites'), filter('q.sites')))).lazy, 1, 'and a picker over it');
  assert.equal(pageQueries(page(folded(chart('q.sites'), panel('ref', 'q.groups')))).lazy, 2, 'another list counts');
  assert.deepEqual(pageQueries(page(panel('ref', 'q.sites'), chart('q.sites'))), { page: 2, lazy: 0 }, 'a panel on the page counts in the page budget, as before');
});
