// G-PCL-33: one control over a chart whose series count different entities. Each series of another entity than the
// control's names, in `fields`, the field of its own entity that each field the control sends filters; the control's
// filter reaches each series under that series' own field names, and publish checks each mapped field on the
// series' own entity. A series that maps nothing keeps the old rule: its entity must be the control's.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bundleFor } from './helpers.ts';
import { seriesReads } from '../../web/src/blocks/chart/logic.ts';
import { renameFilterFields } from '../../runtime/src/filters.ts';

const TENANT = 'oakridge-tutoring';
// learners and sessions per site: the period is each entity's own date, the site the same name on both
const SESSIONS = { label: 'Sessions', query: 'q.kv.sessions_count', by: 'site_id', fields: { created_at: 'starts_at', site_id: 'site_id' } };
const CHART = {
  type: 'block',
  id: 'by_site',
  block: 'chart@1',
  props: { query: 'q.learners.kpis', by: 'site_id', counts: [{ label: 'Learners', args: { 'f.status': '"active"' } }, SESSIONS] },
};
const PANEL = {
  type: 'block',
  id: 'panel',
  block: 'filter-panel@1',
  props: { targets: ['by_site'], fields: [{ field: 'site_id', kind: 'ref', query: 'q.org_units.list' }, { field: 'created_at', kind: 'date_range' }] },
};
const PERIOD = { type: 'block', id: 'period', block: 'timeframe@1', props: { targets: ['by_site'], field: 'created_at' } };

const build = (nodes: any[]) =>
  bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.kv.sessions_count'] = { entity: 'occurrence', kind: 'count', fields: ['count'] };
    for (const r of Object.values<any>(f.cedar.roles)) if (r.queries?.includes('q.learners.kpis')) r.queries.push('q.kv.sessions_count');
    // only the nodes under test, so the page's query budget holds the chart's reads and the picker's
    f.pages['page.learners'].layout.children = structuredClone(nodes);
  });
const codes = (nodes: any[]) => build(nodes).errors.map((e) => `${e.code}:${[e.params.count, e.params.field, e.params.entities, e.params.entity].filter((x) => x !== undefined).join(',')}`);
const withSessions = (s: object) => ({ ...CHART, props: { ...CHART.props, counts: [CHART.props.counts[0], { ...SESSIONS, ...s }] } });

test('G-PCL-33: ONE CONTROL OVER SERIES OF TWO ENTITIES VALIDATES WHEN EACH SERIES MAPS THE FIELDS', () => {
  assert.deepEqual(codes([CHART, PANEL]), [], 'G-PCL-33: a panel over learners and sessions validates');
  assert.deepEqual(codes([withSessions({ fields: { created_at: 'starts_at' } }), PERIOD]), [], 'G-PCL-33: A PERIOD OVER LEARNERS AND SESSIONS VALIDATES');
  assert.deepEqual(codes([CHART, PANEL, PERIOD]), [], 'G-PCL-33: a panel and a period over one chart, the map holding the fields of both');
});

test('G-PCL-33: A SERIES OF ANOTHER ENTITY THAT MAPS NO FIELD IS STILL REFUSED', () => {
  const { fields: _, ...bare } = SESSIONS;
  const none = codes([{ ...CHART, props: { ...CHART.props, counts: [CHART.props.counts[0], bare] } }, PANEL]);
  assert.ok(none.includes('ui.filter.target_entity_mismatch:learner,occurrence'), `G-PCL-33: SERIES OF ANOTHER ENTITY NOT MAPPED: ${none}`);
});

test('G-PCL-33: A SERIES THAT MAPS ONLY SOME OF THE CONTROL FIELDS IS REFUSED, NAMING THE FIELD', () => {
  const some = codes([withSessions({ fields: { created_at: 'starts_at' } }), PANEL]);
  assert.ok(some.includes('ui.filter.series_field_unmapped:1,site_id'), `G-PCL-33: A CONTROL FIELD A SERIES LEAVES UNMAPPED: ${some}`);
});

test('G-PCL-33: A MAPPED FIELD IS CHECKED ON THE SERIES OWN ENTITY', () => {
  // occurrence has no created_at, and its title takes no range
  const missing = codes([withSessions({ fields: { created_at: 'created_at', site_id: 'site_id' } }), PANEL]);
  assert.ok(missing.includes('ui.filter.series_not_filterable:1,created_at,occurrence'), `G-PCL-33: A MAPPED FIELD THE SERIES ENTITY CANNOT FILTER: ${missing}`);
  const op = codes([withSessions({ fields: { created_at: 'title', site_id: 'site_id' } }), PANEL]);
  assert.ok(op.includes('ui.filter.series_bad_operator:1,title,occurrence'), `G-PCL-33: A MAPPED FIELD WITHOUT THE CONTROL OPERATOR: ${op}`);
  const period = codes([withSessions({ fields: { created_at: 'title', site_id: 'site_id' } }), PERIOD]);
  assert.ok(period.some((c) => c.startsWith('ui.timeframe.bad_field:') && c.endsWith('occurrence')), `G-PCL-33: A PERIOD OVER A MAPPED FIELD WITHOUT RELATIVE: ${period}`);
  // a map key the control does not send is a typo: refused
  const stray = codes([withSessions({ fields: { created_at: 'starts_at', site_id: 'site_id', levle: 'kind' } }), PANEL]);
  assert.ok(stray.includes('ui.filter.series_field_unknown:1,levle'), `G-PCL-33: A MAP KEY NO CONTROL SENDS: ${stray}`);
});

test('G-PCL-33: A PERIOD OVER A CHART CHECKS EVERY SERIES, NOT ONLY THE CHART QUERY', () => {
  // before: the series list was read under a name the chart does not use, so a series of another entity went unchecked
  const { fields: _, ...bare } = SESSIONS;
  const unchecked = codes([{ ...CHART, props: { ...CHART.props, counts: [CHART.props.counts[0], bare] } }, PERIOD]);
  assert.ok(unchecked.some((c) => c.startsWith('ui.timeframe.bad_field:') && c.endsWith('occurrence')), `G-PCL-33: PERIOD CHECKS EACH SERIES: ${unchecked}`);
});

test('G-PCL-33: EACH SERIES IS SENT THE CONTROL FILTER UNDER ITS OWN FIELD NAMES', () => {
  const filter = JSON.stringify({ and: [{ field: 'site_id', op: 'eq', value: 's-1' }, { field: 'created_at', op: 'range', from: '2026-01-01', to: '2026-02-01' }] });
  const reads = seriesReads(CHART.props as any, (a) => Object.fromEntries(Object.entries(a ?? {}).map(([k, v]) => [k, JSON.parse(v)])), filter);
  const learners = JSON.parse(reads[0].args.filter);
  const sessions = JSON.parse(reads[1].args.filter);
  assert.deepEqual(learners.and.map((t: any) => t.field), ['site_id', 'created_at'], 'G-PCL-33: THE LEARNER SERIES KEEPS THE CONTROL FIELDS');
  assert.deepEqual(sessions.and.map((t: any) => t.field), ['site_id', 'starts_at'], 'G-PCL-33: THE SESSION SERIES IS SENT ITS OWN DATE');
  assert.equal(sessions.and[1].from, '2026-01-01', 'the term keeps its values');
  assert.equal(reads[0].args['f.status'], 'active', 'the fixed args stay');
});

test('G-PCL-33: RENAMING REACHES NESTED TERMS AND LEAVES OTHER KEYS AND BAD JSON AS THEY ARE', () => {
  const nested = JSON.stringify({ or: [{ field: 'created_at', op: 'relative', span: 'this_month' }, { not: { field: 'value', op: 'eq', value: 'created_at' } }] });
  assert.deepEqual(JSON.parse(renameFilterFields(nested, { created_at: 'starts_at' })), { or: [{ field: 'starts_at', op: 'relative', span: 'this_month' }, { not: { field: 'value', op: 'eq', value: 'created_at' } }] }, 'G-PCL-33: NESTED TERMS RENAMED, VALUES NOT');
  assert.equal(renameFilterFields('not json', { a: 'b' }), 'not json');
  assert.equal(renameFilterFields('', { a: 'b' }), '');
  assert.equal(renameFilterFields(nested, undefined), nested);
});

// pre-review: what a control sends is worked out as the renderers send it, and a mapped field holds the same values
const onlySessions = (fields: Record<string, string>) => ({ ...CHART, props: { ...CHART.props, counts: [{ ...SESSIONS, fields }] } });
const panelOf = (field: object) => ({ ...PANEL, props: { ...PANEL.props, fields: [field] } });

test('G-PCL-33: A BAR FIELD WRITTEN AS AN OBJECT SENDS EVERY OPERATOR ITS FIELD TAKES, CHECKED ON EACH SERIES', () => {
  const bar = (field: string | object) => ({ type: 'block', id: 'bar', block: 'filter-bar@1', props: { targets: ['by_site'], fields: [field] } });
  const plain = codes([onlySessions({ created_at: 'title' }), bar('created_at')]);
  const object = codes([onlySessions({ created_at: 'title' }), bar({ field: 'created_at' })]);
  assert.ok(plain.includes('ui.filter.series_bad_operator:0,title,occurrence'), `a bar field named: ${plain}`);
  assert.ok(object.includes('ui.filter.series_bad_operator:0,title,occurrence'), `G-PCL-33: A BAR FIELD AS AN OBJECT IS CHECKED: ${object}`);
});

test('G-PCL-33: YES OR NO OVER A REFERENCE IS CHECKED AS IS SET OR IS EMPTY ON EACH SERIES', () => {
  // occurrence.site_id serves eq and in only: the panel sends is_empty or is_not_empty over a reference
  const yesNo = codes([onlySessions({ group_id: 'site_id' }), panelOf({ field: 'group_id', kind: 'yes_no' })]);
  assert.ok(yesNo.includes('ui.filter.series_bad_operator:0,site_id,occurrence'), `G-PCL-33: YES OR NO OVER A REFERENCE SENDS IS EMPTY: ${yesNo}`);
  // and a reference that takes them passes
  assert.deepEqual(codes([onlySessions({ group_id: 'engagement_id' }), panelOf({ field: 'group_id', kind: 'yes_no' })]).filter((c) => c.startsWith('ui.filter.series_bad_operator')), []);
});

test('G-PCL-33: A MAPPED FIELD HOLDS THE SAME KIND OF VALUE: TYPE, REFERENCE TARGET, OPTIONS', () => {
  const date = codes([onlySessions({ birth_date: 'starts_at' }), panelOf({ field: 'birth_date', kind: 'date_range' })]);
  assert.ok(date.includes('ui.filter.series_field_mismatch:0,starts_at,occurrence'), `G-PCL-33: A DAY MAPPED TO A TIMESTAMP: ${date}`);
  const ref = codes([onlySessions({ site_id: 'engagement_id' }), panelOf({ field: 'site_id', kind: 'ref', query: 'q.org_units.list' })]);
  assert.ok(ref.includes('ui.filter.series_field_mismatch:0,engagement_id,occurrence'), `G-PCL-33: A REFERENCE MAPPED TO ANOTHER TARGET: ${ref}`);
  const options = codes([onlySessions({ mode: 'kind' }), panelOf({ field: 'mode', kind: 'chips' })]);
  assert.ok(options.includes('ui.filter.series_field_mismatch:0,kind,occurrence'), `G-PCL-33: OPTIONS THE SERIES FIELD DOES NOT HOLD: ${options}`);
  assert.deepEqual(codes([onlySessions({ mode: 'delivery_mode' }), panelOf({ field: 'mode', kind: 'chips' })]), [], 'G-PCL-33: THE SAME OPTIONS UNDER ANOTHER NAME PASS');
});

test('G-PCL-33: A PERIOD OVER A CHART CHECKS THE DATE ONLY ON THE QUERIES ITS SERIES READ', () => {
  // every series names its own query: the chart's own query is read by none, so its entity needs no date
  const sessionsOnly = { ...CHART, props: { ...CHART.props, query: 'q.kv.sessions_count', counts: [{ label: 'Sessions', fields: { created_at: 'starts_at' } }] } };
  assert.deepEqual(codes([sessionsOnly, PERIOD]), [], 'G-PCL-33: A PERIOD MAPPED ON EVERY SERIES NEEDS NOTHING MORE');
});
