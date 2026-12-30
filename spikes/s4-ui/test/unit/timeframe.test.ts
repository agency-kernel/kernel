// timeframe@1 (f-stats-period): one period for a dashboard. The choice is in the address and becomes a `relative` term
// on each target's own date field, whatever the target's entity; a tile that compares reads the same calendar span
// one period back and shows the change, with no trend when the period before counted nothing or for all time.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pageQueries } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { entryArgs, timeframeChoice, timeframeState, previousFilter, previousTerm, stateKey, tableFilter, trend } from '@s4/runtime';
import { choiceOptions, trendText } from '../../web/src/blocks/timeframe/logic.ts';
import { bundleFor } from './helpers.ts';

const S = { s: (_k: string, f?: string) => f ?? _k };
const doc = (props: any) => ({ type: 'stack', id: 'root', children: [{ type: 'block', id: 'period', block: 'timeframe@1', props }] });

test('the address names the choice; each target gets a term on its own field, none for all time', () => {
  const props = { targets: ['kpi_a', 'sessions'], field: 'created_at', fields: { sessions: 'starts_at' } };
  assert.deepEqual(timeframeChoice(props, 'period', {}), 'this_month', 'the first default until the reader picks');
  const st = timeframeState(doc(props), { period: 'this_year' });
  assert.deepEqual(JSON.parse(st[stateKey.timeframe('kpi_a')]), { field: 'created_at', op: 'relative', span: 'this_year' });
  assert.deepEqual(JSON.parse(st[stateKey.timeframe('sessions')]), { field: 'starts_at', op: 'relative', span: 'this_year' }, 'PERIOD: OWN FIELD PER TARGET');
  assert.deepEqual(timeframeState(doc(props), { period: 'all' }), {}, 'all time narrows nothing');
  assert.deepEqual(timeframeState(doc(props), { period: 'fortnight' }), timeframeState(doc(props), {}), 'an unknown choice is the first');
  const counted = { ...props, spans: [{ span: 'last_days', n: 30 }, 'all'] };
  assert.deepEqual(JSON.parse(timeframeState(doc(counted), { period: 'last_days:30' })[stateKey.timeframe('kpi_a')]), { field: 'created_at', op: 'relative', span: 'last_days', n: 30 });
  // a table's preset, its controls and the period all hold
  const both = tableFilter({ [stateKey.preset('t')]: '{"field":"status","op":"eq","value":"a"}', [stateKey.timeframe('t')]: '{"field":"created_at","op":"relative","span":"this_week"}' }, 't');
  assert.equal(JSON.parse(both).and.length, 2, 'PERIOD: ANDED WITH THE PRESET');
  assert.deepEqual(choiceOptions(S, undefined).map((o) => o.value), ['this_month', 'last_3_months', 'this_year', 'all']);
});

test('the period before: a calendar span one back, none for a counted span or past the limit; the change', () => {
  assert.deepEqual(previousTerm({ field: 'f', op: 'relative', span: 'this_month' }), { field: 'f', op: 'relative', span: 'this_month', back: 1 }, 'PERIOD: ONE BACK');
  assert.equal(previousTerm({ field: 'f', op: 'relative', span: 'last_days', n: 30 }), null, 'a counted span has no calendar edges');
  assert.equal(previousTerm({ field: 'f', op: 'relative', span: 'this_year', back: 12 }), null, 'past records.filter_max_back');
  assert.equal(previousTerm(null), null, 'all time');
  const st = { [stateKey.timeframe('kpi')]: '{"field":"created_at","op":"relative","span":"this_week"}', [stateKey.filter('kpi')]: '{"field":"status","op":"eq","value":"active"}' };
  assert.deepEqual(JSON.parse(previousFilter(st, 'kpi')!), { and: [{ field: 'status', op: 'eq', value: 'active' }, { field: 'created_at', op: 'relative', span: 'this_week', back: 1 }] }, 'the other filters kept');
  assert.equal(previousFilter({}, 'kpi'), null);
  assert.equal(trend(12, 0), null, 'PERIOD: NO TREND WHEN BEFORE IS 0');
  assert.deepEqual(trend(15, 12), { dir: 'up', pct: 25 });
  assert.deepEqual(trend(9, 12), { dir: 'down', pct: -25 });
  assert.deepEqual(trend(12, 12), { dir: 'flat', pct: 0 });
  assert.equal(trend(undefined, 3), null);
  const en = { s: (k: string, f?: string) => ({ 'tile.trend.down': '{pct}% on the period before' })[k] ?? f ?? k };
  assert.equal(trendText(en, { dir: 'down', pct: -25 }), '▼ 25% on the period before', 'the core strings word it');
  assert.equal(trendText(S, { dir: 'flat', pct: 0 }), '= same as the one before');
});

test('the compiler: targets of any entity on a field that takes relative; a tile compares only under a period', () => {
  const p = BLOCK_PROPS['timeframe@1'];
  assert.ok(p.safeParse({ targets: ['a'], field: 'f', spans: ['this_year', 'all'] }).success);
  assert.ok(!p.safeParse({ targets: ['a'], field: 'f', spans: ['this_year', 'this_month', 'today', 'this_week', 'last_3_months', 'all'] }).success, 'one segmented row: five at most');
  const t = 'oakridge-tutoring';
  const page = (period: any, compare = true) => (f: any) => {
    f.tenant.queries['q.sessions.count'] = { entity: 'occurrence', kind: 'count', fields: ['count'] };
    const layout = f.pages['page.learners'].layout;
    // the tiles alone, inside the page's query budget
    layout.children = layout.children.filter((n: any) => n.id === 'kpis');
    const kpis = layout.children[0];
    const tile = kpis.children.find((n: any) => n.id === 'kpi_active');
    delete tile.props.source;
    tile.props.query = 'q.learners.kpis';
    if (compare) tile.props.compare = 'previous';
    kpis.children.push({ type: 'block', id: 'kpi_sessions', block: 'tile@1', props: { query: 'q.sessions.count', label: 'Sessions', value: 'count' } });
    if (period) f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'period', block: 'timeframe@1', props: period });
  };
  const ok = { targets: ['kpi_active', 'kpi_sessions'], field: 'created_at', fields: { kpi_sessions: 'starts_at' } };
  assert.deepEqual(bundleFor(t, page(ok)).errors, [], 'PERIOD: TWO ENTITIES, EACH ON ITS FIELD');
  const bad = bundleFor(t, page({ ...ok, fields: {} })).errors;
  assert.ok(bad.some((e) => e.code === 'ui.timeframe.bad_field' && e.params.target === 'kpi_sessions' && e.params.entity === 'occurrence'), `PERIOD: FIELD OF THE TARGET'S ENTITY ${JSON.stringify(bad)}`);
  const target = bundleFor(t, page({ ...ok, targets: ['kpi_active', 'views'], fields: {} })).errors;
  assert.ok(target.some((e) => e.code === 'ui.filter.unknown_target' && e.params.target === 'views'), JSON.stringify(target));
  const stray = bundleFor(t, page({ targets: ['kpi_active'], field: 'created_at', fields: { kpi_sessions: 'starts_at' } })).errors;
  assert.ok(stray.some((e) => e.code === 'ui.filter.unknown_target' && e.params.target === 'kpi_sessions'), 'a field for a node that is not a target');
  const budget = (f: any) => {
    page(ok)(f);
    const kpis = f.pages['page.learners'].layout.children.find((n: any) => n.id === 'kpis');
    for (let i = 1; i <= 10; i++) kpis.children.push({ type: 'block', id: `extra_${i}`, block: 'tile@1', props: { query: 'q.sessions.count', label: 'Sessions', value: 'count' } });
  };
  // 2 for the comparing tile, 1 for the other, 10 more: 13 figures over a budget of 12
  assert.ok(bundleFor(t, budget).errors.some((e) => e.code === 'ui.limit.figures' && e.params.count === '13'), 'PERIOD: A COMPARING TILE IS TWO READS');
  // folded at first, it stays in the budget of what opens later, and still counts twice
  const folded = { type: 'region', id: 'more', collapsible: { collapsed: true }, children: [{ type: 'block', id: 'kpi', block: 'tile@1', props: { query: 'q.sessions.count', compare: 'previous' } }] };
  assert.deepEqual(pageQueries({ layout: folded }, new Set(['q.sessions.count'])), { page: 0, lazy: 2, figures: 0 }, 'PERIOD: A FOLDED COMPARING TILE IS TWO READS');
  const twice = bundleFor(t, (f) => (page(ok)(f), f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'period2', block: 'timeframe@1', props: { targets: ['kpi_active'], field: 'created_at' } }))).errors;
  assert.ok(twice.some((e) => e.code === 'ui.timeframe.two_periods' && e.params.target === 'kpi_active'), `PERIOD: A SECOND PERIOD SILENTLY WINS ${JSON.stringify(twice)}`);
  const alone = bundleFor(t, page(null)).errors;
  assert.ok(alone.some((e) => e.code === 'ui.tile.compare_without_period' && e.params.node === 'kpi_active'), `PERIOD: COMPARE NEEDS A PERIOD ${JSON.stringify(alone)}`);
});

test('a shared count follows the period: every tile that reads it, beside the filter of its own', () => {
  const t = 'oakridge-tutoring';
  const at = (field: string, kind = 'count') => (f: any) => {
    f.tenant.queries['q.sessions.count'] = { entity: 'occurrence', kind, fields: [kind === 'count' ? 'count' : 'id'] };
    const page = f.pages['page.learners'];
    (page.data ??= {}).held = { query: 'q.sessions.count' };
    const kpis = page.layout.children.find((n: any) => n.id === 'kpis');
    page.layout.children = [{ type: 'block', id: 'period', block: 'timeframe@1', props: { targets: ['held'], field, spans: ['this_term', 'this_school_year'] } }, kpis];
    for (const id of ['one', 'two']) kpis.children.push({ type: 'block', id, block: 'tile@1', props: { source: 'held', label: 'Sessions', value: 'count' } });
  };
  assert.deepEqual(bundleFor(t, at('starts_at')).errors, [], 'SHARED: A PERIOD OVER A COUNT OF THE PAGE');
  assert.ok(bundleFor(t, at('title')).errors.some((e) => e.code === 'ui.timeframe.bad_field' && e.params.entity === 'occurrence'), 'SHARED: THE FIELD IS CHECKED');
  assert.ok(bundleFor(t, at('starts_at', 'list')).errors.some((e) => e.code === 'ui.filter.unknown_target'), 'SHARED: A LIST IS NO FIGURE');
  const both = bundleFor(t, (f) => (at('starts_at')(f), Object.assign(f.pages['page.learners'].layout.children[1].children.at(-1), { id: 'held', props: { query: 'q.sessions.count', label: 'Sessions', value: 'count' } }))).errors;
  assert.ok(both.some((e) => e.code === 'ui.timeframe.two_targets' && e.params.target === 'held'), `SHARED: ONE NAME, TWO THINGS NARROWED ${JSON.stringify(both)}`);
  const st = timeframeState(doc({ targets: ['held'], field: 'starts_at', spans: ['this_term', 'all'] }), {});
  const term = { field: 'starts_at', op: 'relative' as const, span: 'this_term' };
  assert.equal(entryArgs({ by: 'kind' }, st, 'held').filter, JSON.stringify(term), 'SHARED: THE TERM IS SENT');
  assert.equal(entryArgs({ by: 'kind' }, st, 'held').by, 'kind');
  assert.deepEqual(entryArgs({ by: 'kind' }, st, 'other'), { by: 'kind' }, 'SHARED: ANOTHER COUNT IS LEFT ALONE');
  const own = { field: 'status', op: 'eq', value: 'done' };
  assert.deepEqual(JSON.parse(entryArgs({ filter: JSON.stringify(own) }, st, 'held').filter), { and: [own, term] }, 'SHARED: ITS OWN FILTER HOLDS');
  assert.equal(previousTerm(term), null, 'the agency\u2019s term has no period before');
});
