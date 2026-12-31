// G-PCL-34 (k-membership-period): a series may leave a control's field out. In a series' `fields`, a control field
// mapped to null says the series is not narrowed by it: publish accepts it for a field a control of the chart sends
// (still not for another key), checks nothing on the series' entity for it, and the series is sent the controls'
// filter without its terms. The chart says so beside the series.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bundleFor } from './helpers.ts';
import { chartOf, seriesReads, slicesOf } from '../../web/src/blocks/chart/logic.ts';
import { renameFilterFields } from '../../runtime/src/filters.ts';

const TENANT = 'oakridge-tutoring';
// sessions have no `created_at`: without a null map, a period on it is refused for that series
const SESSIONS = { label: 'Sessions', query: 'q.kv.sessions_count', by: 'site_id', fields: { created_at: null, site_id: 'site_id' } };
const CHART = { type: 'block', id: 'by_site', block: 'chart@1', props: { query: 'q.learners.kpis', by: 'site_id', counts: [{ label: 'Learners' }, SESSIONS] } };
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['by_site'], fields: [{ field: 'site_id', kind: 'ref', query: 'q.org_units.list' }, { field: 'created_at', kind: 'date_range' }] } };
const PERIOD = { type: 'block', id: 'period', block: 'timeframe@1', props: { targets: ['by_site'], field: 'created_at' } };
const build = (nodes: any[]) =>
  bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.kv.sessions_count'] = { entity: 'occurrence', kind: 'count', fields: ['count'] };
    for (const r of Object.values<any>(f.cedar.roles)) if (r.queries?.includes('q.learners.kpis')) r.queries.push('q.kv.sessions_count');
    f.pages['page.learners'].layout.children = structuredClone(nodes);
  });
const codes = (nodes: any[]) => build(nodes).errors.map((e) => `${e.code}:${[e.params.count, e.params.field, e.params.entity].filter((x) => x !== undefined).join(',')}`);
const withSessions = (fields: object) => ({ ...CHART, props: { ...CHART.props, counts: [CHART.props.counts[0], { ...SESSIONS, fields }] } });

test('G-PCL-34: a series that leaves a control field out validates, under a panel and a period', () => {
  assert.deepEqual(codes([CHART, PANEL]), [], 'G-PCL-34: A SERIES MAY LEAVE A PANEL FIELD OUT');
  assert.deepEqual(codes([withSessions({ created_at: null }), PERIOD]), [], 'G-PCL-34: A SERIES MAY LEAVE THE PERIOD OUT');
  assert.deepEqual(codes([CHART, PANEL, PERIOD]), [], 'G-PCL-34: a panel and a period, the period left out');
  // left out is a choice, never a default: a field the series does not name is still refused
  const some = codes([withSessions({ site_id: 'site_id' }), PANEL]);
  assert.ok(some.includes('ui.filter.series_field_unmapped:1,created_at'), `G-PCL-34: AN UNNAMED FIELD IS STILL REFUSED: ${some}`);
});

test('G-PCL-34: the schema takes a series field mapped to null', () => {
  const bad = codes([CHART]).filter((c) => c.startsWith('ui.schema'));
  assert.deepEqual(bad, [], 'G-PCL-34: THE SCHEMA TAKES A NULL MAP');
});

test('G-PCL-34: a null key no control of the chart sends is refused', () => {
  const typo = codes([withSessions({ created_at: null, site_id: 'site_id', site: null }), PANEL]);
  assert.ok(typo.includes('ui.filter.series_field_unknown:1,site'), `G-PCL-34: A NULL KEY NO CONTROL SENDS: ${typo}`);
});

test('G-PCL-34: the terms on a field left out are not sent', () => {
  const site = { field: 'site_id', op: 'eq', value: 's1' };
  const period = { field: 'created_at', op: 'relative', value: 'this_year' };
  const left = { created_at: null, site_id: 'site_id' };
  assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify({ and: [site, period] }), left)), site, 'G-PCL-34: A LEFT OUT TERM IS DROPPED FROM AND');
  assert.equal(renameFilterFields(JSON.stringify(period), left), '', 'G-PCL-34: A LONE LEFT OUT TERM SENDS NO FILTER');
  // an `or` holding a term left out no longer narrows: it is left out whole
  const or = { or: [period, { field: 'created_at', op: 'is_empty' }] };
  assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify({ and: [site, or] }), left)), site, 'G-PCL-34: AN OR WITH A LEFT OUT TERM IS DROPPED WHOLE');
  // a `not` holding one, at any depth: the rest of it would leave out records the control keeps
  const closed = { field: 'site_id', op: 'eq', value: 's2' };
  for (const not of [period, { and: [period, closed] }, { or: [{ and: [closed, period] }, closed] }, { not: { and: [closed, period] } }])
    assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify({ and: [site, { not }] }), left)), site, 'G-PCL-34: A NOT WITH A LEFT OUT TERM IS DROPPED WHOLE');
  assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify({ not: { and: [closed, period] } }), { created_at: 'starts_at' })), { not: { and: [closed, { ...period, field: 'starts_at' }] } }, 'a not is renamed inside');
  assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify({ and: [site, period] }), { created_at: 'starts_at', site_id: 'site_id' })), { and: [site, { ...period, field: 'starts_at' }] }, 'renamed as before');
});

test('G-PCL-34: a series read without a control field is marked, and the chart carries it', () => {
  const p: any = { query: 'q.a', by: 'site_id', counts: [{ label: 'Learners' }, { label: 'Sessions', query: 'q.b', fields: { created_at: null, site_id: 'site_id' } }] };
  const filter = JSON.stringify({ and: [{ field: 'site_id', op: 'eq', value: 's1' }, { field: 'created_at', op: 'relative', value: 'this_year' }] });
  const reads = seriesReads(p, (a) => ({ ...(a ?? {}) }), filter);
  assert.deepEqual(JSON.parse(reads[1].args.filter), { field: 'site_id', op: 'eq', value: 's1' }, 'G-PCL-34: THE SERIES IS SENT THE OTHER TERMS ONLY');
  assert.equal(reads[1].unnarrowed, true, 'G-PCL-34: A SERIES LEAVING A FIELD OUT IS MARKED');
  assert.equal(reads[0].unnarrowed, undefined);
  const chart = chartOf(reads, [{ s1: 2 }, { s1: 3 }]);
  assert.deepEqual(chart.counts.map((c) => !!c.unnarrowed), [false, true], 'G-PCL-34: THE CHART KEEPS THE MARK FOR ITS LEGEND');
});

test('G-PCL-34: a donut slice of a series left unnarrowed keeps the mark', () => {
  const p: any = { query: 'q.a', by: 'site_id', counts: [{ label: 'Learners' }, { label: 'Sessions', query: 'q.b', fields: { created_at: null } }] };
  const chart = chartOf(seriesReads(p, (a) => ({ ...(a ?? {}) }), ''), [{ s1: 2 }, { s1: 3 }]);
  assert.deepEqual(slicesOf(chart).map((x) => !!x.unnarrowed), [false, true], 'G-PCL-34: A DONUT SLICE KEEPS THE MARK');
});

test('G-PCL-34: an exists condition on a related entity is kept as it is', () => {
  const ex = { field: 'availability', op: 'exists', where: { field: 'created_at', op: 'range', from: '2026-01-01' } };
  assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify(ex), { created_at: null })), ex, 'G-PCL-34: AN EXISTS WHERE IS NOT EMPTIED');
  assert.deepEqual(JSON.parse(renameFilterFields(JSON.stringify(ex), { created_at: 'starts_at' })), ex, 'G-PCL-34: AN EXISTS WHERE IS NOT RENAMED');
});
