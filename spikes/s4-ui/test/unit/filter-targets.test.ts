// G-PCL-18: a filter bar or panel may target a chart over count queries, as it targets count tiles (G7): every series
// ANDs the control's filter to its own count, so every series counts the control's entity. G-PCL-23: chips over a
// multi-select (matched by any of its values: the kernel serves `contains_any` there, never `in`) send and read back
// `contains_any`; over any other field they keep `in`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';
import { filterOf, shown, stateOf, termOf, wireType, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const CHART = { type: 'block', id: 'by_group', block: 'chart@1', props: { query: 'q.learners.kpis', by: 'group_id', counts: [{ label: 'Active', args: { 'f.status': '"active"' } }] } };
const BAR = { type: 'block', id: 'bar', block: 'filter-bar@1', props: { targets: ['by_group'], fields: [{ field: 'level' }] } };
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['by_group'], fields: [{ field: 'level', kind: 'chips' }] } };

const build = (nodes: any[], mutate: (f: any) => void = () => {}) =>
  bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.kv.sessions_count'] = { entity: 'occurrence', kind: 'count', fields: ['count'] };
    f.tenant.queries['q.ppl.list'] = { entity: 'individual', kind: 'list', fields: ['id', 'first_name', 'modes'] };
    f.tenant.queries['q.ppl.count'] = { entity: 'individual', kind: 'count', fields: ['count'] };
    f.pages['page.learners'].layout.children.unshift(...structuredClone(nodes));
    mutate(f);
  });
const codes = (nodes: any[], mutate?: (f: any) => void) => build(nodes, mutate).errors.map((e) => `${e.code}:${e.params.target ?? e.params.entities ?? e.params.op ?? ''}`);

test('G-PCL-18: A FILTER BAR AND A FILTER PANEL OVER A CHART VALIDATE, THE BAR IS SENT WITH ITS CHART', () => {
  assert.deepEqual(codes([CHART, BAR]), [], 'G-PCL-18: a filter bar over a chart validates');
  assert.deepEqual(codes([CHART, PANEL]), [], 'G-PCL-18: a filter panel over a chart validates');
  assert.deepEqual(codes([CHART, { ...BAR, props: { ...BAR.props, targets: ['by_group', 'list'] } }]), [], 'G-PCL-18: a bar over a chart and a table of one entity');
  const { bundle } = build([CHART, BAR]);
  const doc = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc as any;
  assert.deepEqual(doc.root.children.find((n: any) => n.id === 'bar')?.props.targets, ['by_group']);
});

test('G-PCL-18: A CHART IS A TARGET ONLY OVER COUNT QUERIES OF THE CONTROL ENTITY, ONLY OF A FILTER BAR OR PANEL', () => {
  // a series counting another entity would be sent a filter over fields it does not have
  const other = codes([{ ...CHART, props: { ...CHART.props, counts: [...CHART.props.counts, { label: 'Sessions', query: 'q.kv.sessions_count', by: 'cohort_id' }] } }, BAR]);
  assert.ok(other.includes('ui.filter.target_entity_mismatch:learner,occurrence'), `G-PCL-18: every series counts the bar's entity: ${other}`);
  // a chart over a list query
  const list = codes([{ ...CHART, props: { ...CHART.props, query: 'q.learners.list' } }, BAR]);
  assert.ok(list.includes('ui.filter.unknown_target:by_group'), `G-PCL-18: a chart over a list query is no target: ${list}`);
  const listSeries = codes([{ ...CHART, props: { ...CHART.props, counts: [{ label: 'Listed', query: 'q.learners.list' }] } }, BAR]);
  assert.ok(listSeries.includes('ui.filter.unknown_target:by_group'), `G-PCL-18: a series over a list query: ${listSeries}`);
  // saved views hold a table's columns and sort too: a chart is not theirs
  const views = codes([CHART], (f) => (f.pages['page.learners'].layout.children.find((n: any) => n.id === 'views').props.targets = ['by_group']));
  assert.ok(views.includes('ui.filter.unknown_target:by_group'), `G-PCL-18: saved views never target a chart: ${views}`);
});

const TABLE = { type: 'block', id: 'people', block: 'table@2', props: { query: 'q.ppl.list', columns: ['first_name'] } };
const MODES = { type: 'block', id: 'ppl_panel', block: 'filter-panel@1', props: { targets: ['people'], fields: [{ field: 'modes', kind: 'chips' }] } };

test('G-PCL-23: CHIPS OVER A MULTI-SELECT VALIDATE, THE KERNEL SERVES CONTAINS_ANY THERE', () => {
  assert.deepEqual(codes([TABLE, MODES]), [], 'G-PCL-23: chips over a multi-select validate');
  // another kind still asks for its own operator, which a multi-select does not serve
  const ref = codes([TABLE, { ...MODES, props: { ...MODES.props, fields: [{ field: 'modes', kind: 'ref' }] } }]);
  assert.ok(ref.includes('ui.filter.bad_operator:eq'), `a ref widget over a multi-select is refused: ${ref}`);
  // a list of references is served contains_any too, but no renderer draws chips over it: publish still refuses them
  for (const field of ['subject_ids', 'level_ids', 'programme_ids']) {
    const refs = codes([TABLE, { ...MODES, props: { ...MODES.props, fields: [{ field, kind: 'chips' }] } }]);
    assert.ok(refs.includes('ui.filter.bad_operator:in'), `G-PCL-23: chips over a list of references are refused: ${field} ${refs}`);
  }
});

const MULTI = { name: 'modes', type: 'json', label: 'Modes', rules: { multiple: true }, options: [{ value: 'remote', label: 'Remote' }, { value: 'in_person', label: 'In person' }] } as any;
const LEVEL = { name: 'level', type: 'text', label: 'Level', rules: {}, options: [{ value: 'high', label: 'High' }] } as any;
const meta = (ops: Record<string, string[]>) => ({ entity: 'individual', fields: [MULTI, LEVEL], states: [], list: { search: [], filter: Object.keys(ops), sort: [], operators: ops } }) as any;
const F: PanelField[] = [{ field: 'modes', kind: 'chips' }, { field: 'level', kind: 'chips' }];

test('G-PCL-23: CHIPS OVER A MULTI-SELECT SEND CONTAINS_ANY AND READ IT BACK, OTHER CHIPS KEEP IN', () => {
  assert.equal(wireType(MULTI), 'many', 'G-PCL-23: a multi-select reads as many');
  assert.equal(wireType(LEVEL), 'text');
  assert.deepEqual(termOf(F[0], { values: ['remote'] }, 'many'), { field: 'modes', op: 'contains_any', values: ['remote'] }, 'G-PCL-23: chips over a multi-select send contains_any');
  assert.deepEqual(termOf(F[1], { values: ['high'] }, 'text'), { field: 'level', op: 'in', values: ['high'] });
  const typeOf = (n: string) => wireType(n === 'modes' ? MULTI : LEVEL);
  const f = filterOf(F, { modes: { values: ['remote', 'in_person'] }, level: { values: ['high'] } }, typeOf);
  assert.deepEqual(f, { and: [{ field: 'modes', op: 'contains_any', values: ['remote', 'in_person'] }, { field: 'level', op: 'in', values: ['high'] }] });
  assert.deepEqual(stateOf(F, f), { modes: { values: ['remote', 'in_person'] }, level: { values: ['high'] } }, 'G-PCL-23: a contains_any term reads back into its chips');
});

test('G-PCL-23: CHIPS OVER A MULTI-SELECT ARE DRAWN WHEN THE SERVER SERVES CONTAINS_ANY', () => {
  assert.equal(shown(F[0], meta({ modes: ['contains_any', 'is_empty', 'is_not_empty'] }))?.name, 'modes', 'G-PCL-23: chips over a multi-select are drawn');
  assert.equal(shown(F[0], meta({ modes: ['is_empty'] })), null);
  assert.equal(shown(F[1], meta({ level: ['eq', 'in', 'not_in'] }))?.name, 'level');
});
