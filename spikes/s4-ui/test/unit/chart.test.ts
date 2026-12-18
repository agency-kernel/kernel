// chart@1: props are closed and bounded, every catalogue case parses; each series reads its own count (the chart's
// query unless it names one) grouped by the category field, with a control's filter ANDed to a fixed one; categories
// are every value any series has, ordered by total, then name, then value, cut to the top N; donut and line geometry.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { BLOCK_PROPS } from '@s4/schema';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';
import { chartOf, donutArcs, linePoints, maxValue, pct, seriesColor, seriesReads, slicesOf, subtitleText, visibleChart, type ChartProp } from '../../web/src/blocks/chart/logic.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const id = (a: Record<string, string> | undefined) => ({ ...(a ?? {}) });

test('every chart catalogue case is valid chart@1 props; chart props stay closed and bounded', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/chart/examples.yaml'), 'utf8')).cases;
  assert.ok(cases.length >= 5);
  for (const c of cases) assert.ok(BLOCK_PROPS['chart@1'].safeParse(c.node.props).success, c.id);
  const ok = { query: 'q.x', by: 'group_id', counts: [{ label: 'A' }] };
  assert.ok(BLOCK_PROPS['chart@1'].safeParse(ok).success);
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, colour: '#f00' }).success, false, 'no colour values');
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, counts: [{ label: 'A', color: '#f00' }] }).success, false, 'no colour values on a series');
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, counts: [] }).success, false, 'at least one series');
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, counts: Array.from({ length: 9 }, () => ({ label: 'A' })) }).success, false, 'at most 8 series');
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, top: 51 }).success, false, 'top at most 50');
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, kind: 'pie3d' }).success, false, 'a known kind');
  assert.equal(BLOCK_PROPS['chart@1'].safeParse({ ...ok, by: 'a.b' }).success, false, 'by is a field name');
});

test('each series reads its count grouped by the category field; a control filter is ANDed to a fixed one', () => {
  const p: ChartProp = {
    query: 'q.a.count',
    args: { filter: '{"field":"x","op":"eq","value":"1"}' },
    by: 'unit_id',
    counts: [{ label: 'Open', args: { 'f.status': 'open' } }, { label: 'Other', query: 'q.b.count', by: 'site_id', tone: 'brand' }],
  };
  const control = '{"field":"y","op":"eq","value":"2"}';
  const [a, b] = seriesReads(p, id, control);
  assert.equal(a.query, 'q.a.count');
  assert.equal(b.query, 'q.b.count', "a series' own query");
  assert.equal(a.args.by, 'unit_id');
  assert.equal(b.args.by, 'site_id', "a series' own category field");
  assert.equal(a.args['f.status'], 'open');
  assert.equal(b.args['f.status'], undefined, "one series' args never reach another");
  assert.deepEqual(JSON.parse(a.args.filter), { and: [{ field: 'x', op: 'eq', value: '1' }, { field: 'y', op: 'eq', value: '2' }] }, 'the fixed filter is kept, not replaced');
  assert.equal(a.tone, 'category.1', 'a tone by position');
  assert.equal(b.tone, 'brand');
  assert.equal(seriesReads({ ...p, args: undefined }, id).every((r) => !('filter' in r.args)), true, 'no filter: none sent');
  assert.equal(seriesReads({ ...p, counts: Array.from({ length: 12 }, () => ({ label: 'x' })) }, id).length, 8, 'at most 8 series read');
  assert.equal(seriesReads({ ...p, counts: [{ label: 'x', tone: '#ff0000' }] }, id)[0].tone, 'neutral', 'a colour value is no tone');
});

const reads = (n: number) => seriesReads({ query: 'q', by: 'g', counts: Array.from({ length: n }, (_, i) => ({ label: `S${i}` })) }, id);

test('categories: every value of any series, zero where a series has none, ordered by total then name then value, top N', () => {
  const c = chartOf(reads(2), [{ a: 3, b: 1, c: 2 }, { b: 4, d: 2, e: 0 }], { top: 3, names: { c: 'Zeta', d: 'Alpha' } });
  assert.deepEqual(
    c.categories.map((x) => [x.key, x.values, x.total]),
    [
      ['b', [1, 4], 5],
      ['a', [3, 0], 3],
      ['d', [0, 2], 2], // ties with c (2): Alpha before Zeta
    ],
    'ties on total go by name',
  );
  assert.equal(c.categories[2].label, 'Alpha');
  assert.equal(c.max, 5);
  assert.equal(maxValue(c), 4);
  assert.deepEqual(c.counts.map((s) => s.total), [4, 6], 'series totals over the shown categories');
  // same name: the value decides, so the server's order never shows through
  const t = chartOf(reads(1), [{ y: 1, x: 1 }], { names: { x: 'Same', y: 'Same' } });
  assert.deepEqual(t.categories.map((x) => x.key), ['x', 'y']);
  assert.equal(chartOf(reads(1), [Object.fromEntries(Array.from({ length: 30 }, (_, i) => [`k${i}`, 1]))]).categories.length, 10, 'top 10 by default');
  // named after the cut: the chosen categories stay, an unnamed one never pushes a named one out
  const cut = chartOf(reads(1), [{ a: 1, b: 1, c: 1 }], { top: 2 }).categories.map((x) => x.key);
  const named = chartOf(reads(1), [{ a: 1, b: 1, c: 1 }], { top: 2, names: { a: 'Z', b: 'Y' }, only: cut });
  assert.deepEqual(named.categories.map((x) => x.key), ['b', 'a'], 'named after the cut, the chosen categories stay');
});

test('categories: no zero, negative or non-numeric count; a name only from the names given', () => {
  const c = chartOf(reads(1), [{ a: 0, b: -2, c: 'x' as any, d: 2 }], { names: Object.create({ d: 'inherited' }) });
  assert.deepEqual(c.categories.map((x) => x.key), ['d']);
  assert.equal(c.categories[0].label, 'd', 'an inherited name is not a name');
  assert.deepEqual(chartOf(reads(2), [{}, {}]).categories, [], 'nothing to show');
});

test('donut: one slice per series when there are several, else per category; arcs sum to the circle', () => {
  const two = chartOf(reads(2), [{ a: 1, b: 1 }, { a: 2 }]);
  assert.deepEqual(slicesOf(two).map((s) => [s.label, s.value]), [['S0', 2], ['S1', 2]]);
  const one = chartOf(reads(1), [{ a: 3, b: 1 }]);
  assert.deepEqual(slicesOf(one).map((s) => [s.label, s.value, s.tone]), [['a', 3, 'category.1'], ['b', 1, 'category.2']]);
  const arcs = donutArcs([3, 1], 100);
  assert.deepEqual(arcs, [{ dash: 75, offset: -0 }, { dash: 25, offset: -75 }]);
  assert.deepEqual(donutArcs([0, 0], 100), [{ dash: 0, offset: -0 }, { dash: 0, offset: -0 }]);
});

test('line points and bar lengths scale to the largest value; an empty scale draws nothing', () => {
  assert.equal(linePoints([0, 5, 10], 10, 100, 50), '0,50 50,25 100,0');
  assert.equal(linePoints([4], 0, 100, 50), '50,50');
  assert.equal(pct(1, 3), '33.33%');
  assert.equal(pct(1, 0), '0%');
});

test('a chart reaches the web document; a client without it gets the update notice in its place', () => {
  const node = { type: 'block', id: 'kv_chart', block: 'chart@1', props: { query: 'q.learners.kpis', by: 'group_id', kind: 'stacked_bar', counts: [{ label: 'Active', args: { 'f.status': 'active' } }] } };
  const { bundle, errors } = bundleFor('oakridge-tutoring', (f: any) => f.pages['page.learners'].layout.children.unshift(structuredClone(node)));
  assert.deepEqual(errors, []);
  const find = (n: any): any => (n?.id === 'kv_chart' ? n : (n?.children ?? []).map(find).find(Boolean));
  for (const [client, block] of [['web-1', 'chart@1'], ['native-1.4', 'notice@1']] as const) {
    const c = core.clients.find((x) => x.id === client)!;
    const doc: any = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: c, locale: 'en', route: 'page.learners' }).doc;
    assert.equal(find(doc.root)?.block, block, client);
  }
});

test('a role without one series query loses that series only; without any, the chart is pruned', () => {
  const chartOn = (counts: any[], ...denied: string[]) => {
    const node = { type: 'block', id: 'kv_chart', block: 'chart@1', props: { query: 'q.learners.kpis', by: 'group_id', counts } };
    const { bundle, errors } = bundleFor('oakridge-tutoring', (f: any) => {
      // the chart alone on the page, so its series stay under the page's query limit
      f.pages['page.learners'].layout.children = [node];
      f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => !denied.includes(q));
    });
    assert.deepEqual(errors, []);
    const find = (n: any): any => (n?.id === 'kv_chart' ? n : (n?.children ?? []).map(find).find(Boolean));
    const { doc } = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: core.clients[0], locale: 'en', route: 'page.learners' });
    assert.ok('root' in doc, 'a web client gets the screen, not the update notice');
    return find(doc.root);
  };
  const labels = (c: any) => c?.props.counts.map((x: any) => x.label);
  const mixed = [{ label: 'All' }, { label: 'Listed', query: 'q.learners.list' }];
  assert.deepEqual(labels(chartOn(mixed)), ['All', 'Listed'], 'a role with every query keeps every series');
  assert.deepEqual(labels(chartOn(mixed, 'q.learners.list')), ['All'], 'a denied series query drops that series only');
  assert.equal(chartOn(mixed, 'q.learners.list', 'q.learners.kpis'), undefined, 'denied the chart query, the chart is pruned');
  const own = [{ label: 'Listed', query: 'q.learners.list' }, { label: 'Cohorts', query: 'q.cohorts.list' }];
  assert.equal(chartOn(own, 'q.learners.list', 'q.cohorts.list'), undefined, 'with every series denied the chart is pruned, never drawn empty');
});

test('G-PCA2-4: subtitle, empty and error texts, opacity and toggles are typed and bounded', () => {
  const ok = { query: 'q.x', by: 'group_id', counts: [{ label: 'A', opacity: 0.7 }] };
  const parse = (p: unknown) => BLOCK_PROPS['chart@1'].safeParse(p).success;
  assert.ok(parse({ ...ok, subtitle: { one: '{count} site', other: '{count} sites' }, empty: { title: 'None', hint: 'Change the period' }, error: 'Failed', toggles: true }));
  assert.ok(parse({ ...ok, subtitle: '{count} sites' }));
  assert.equal(parse({ ...ok, counts: [{ label: 'A', opacity: 1.5 }] }), false, 'opacity at most 1');
  assert.equal(parse({ ...ok, counts: [{ label: 'A', opacity: 0 }] }), false, 'opacity at least 0.1');
  assert.equal(parse({ ...ok, empty: { hint: 'x' } }), false, 'an empty text has a title');
  assert.equal(parse({ ...ok, subtitle: { one: 'x' } }), false, 'a plural subtitle has both forms');
});

test('G-PCA2-4: a series at an opacity is its tone mixed with transparency; at 1 the plain tone', () => {
  const p: ChartProp = { query: 'q.a', by: 'site_id', counts: [{ label: 'Open', tone: 'danger', opacity: 0.7 }, { label: 'Done', tone: 'success', opacity: 1 }] };
  const [a, b] = seriesReads(p, id);
  assert.equal(a.opacity, 0.7);
  assert.equal(b.opacity, undefined);
  const c = chartOf([a, b], [{ s1: 2 }, { s1: 1 }]);
  assert.equal(c.counts[0].color, 'color-mix(in srgb, var(--color-status-danger) 70%, transparent)');
  assert.equal(c.counts[1].color, seriesColor(b));
  assert.equal(seriesColor(b), 'var(--color-status-success)');
});

test('G-PCA2-4: subtitle text by count, plural forms and {count}', () => {
  const s = { one: '{count} site · by total', other: '{count} sites · by total' };
  assert.equal(subtitleText(s, 1, 'en'), '1 site · by total');
  assert.equal(subtitleText(s, 12, 'en'), '12 sites · by total');
  assert.equal(subtitleText({ one: '{count} site', other: '{count} sites' }, 0, 'fr'), '0 site', 'French: 0 is singular');
  assert.equal(subtitleText('{count} sites', 1200, 'en'), '1,200 sites');
  assert.equal(subtitleText(undefined, 3, 'en'), null);
});

test('G-PCA2-4: a series switched off leaves the drawing and the totals; the same categories stay', () => {
  const p: ChartProp = { query: 'q.a', by: 'site_id', counts: [{ label: 'A' }, { label: 'B' }] };
  const reads = seriesReads(p, id);
  const counts: Record<string, number>[] = [{ x: 1, y: 3, z: 1 }, { x: 6, w: 9 }];
  const full = chartOf(reads, counts, { top: 3 });
  assert.deepEqual(full.categories.map((c) => c.key), ['w', 'x', 'y']);
  const only = full.categories.map((c) => c.key);
  const off = visibleChart(reads, counts, [true, false], { top: 3, only });
  assert.deepEqual(off.categories.map((c) => [c.key, c.total]), [['y', 3], ['x', 1]], 'B off: w has nothing left, z was never shown');
  assert.deepEqual(off.counts.map((s) => s.label), ['A']);
  assert.deepEqual(visibleChart(reads, counts, [], { top: 3, only }), full, 'all on: the chart itself');
});

test('G-PCA2-8: a chart loads as one query of the page budget, however many series and names it reads', () => {
  const qs = ['q.learners.list', 'q.cohorts.list', 'q.learners.kpis'];
  const chart = (id: string) => ({ type: 'block', id, block: 'chart@1', props: { query: 'q.learners.kpis', by: 'group_id', categories: { query: 'q.cohorts.list' }, counts: [{ label: 'A' }, { label: 'B', query: 'q.learners.kpis' }, { label: 'C', query: 'q.learners.kpis' }] } });
  const pageWith = (charts: number, data = qs) => (f: any) => {
    f.pages['page.budget'] = { format: 'ui/1', id: 'page.budget', route: '/budget', title: 'x', data: Object.fromEntries(data.map((q, i) => [`d${i}`, { query: q }])), layout: { type: 'stack', id: 'root', children: Array.from({ length: charts }, (_, i) => chart(`c${i}`)) } };
  };
  const limit = (m: (f: any) => void) => bundleFor('oakridge-tutoring', m).errors.filter((e) => e.code === 'ui.limit.queries' && e.params.page === 'page.budget');
  assert.deepEqual(limit(pageWith(3)), [], 'G-PCA2-8: 3 page queries and 3 charts of 5 reads each fit the 6');
  assert.deepEqual(limit(pageWith(4)).map((e) => e.params.count), ['7'], 'one chart more: 7, over the budget');
});
