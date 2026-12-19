// G7: count tiles over the period the reader picks. A filter bar (or panel) may target count tiles that read their own
// count query, next to or instead of tables; its state is the tiles' `filter` argument, ANDed with the query's own.
// A tile bound to a page data entry (shared by several blocks), a list query, or a saved view over a tile is refused.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const PERIOD = { type: 'block', id: 'period', block: 'filter-bar@1', props: { targets: ['kpi_active'], fields: [{ field: 'created_at', ops: ['relative'] }] } };

/** oakridge's learners page with its active tile reading the count query itself, and a period bar. */
function withPeriod(f: any, bar: any = PERIOD) {
  const page = f.pages['page.learners'];
  const grid = page.layout.children.find((n: any) => n.id === 'kpis');
  const t = grid.children.find((n: any) => n.id === 'kpi_active');
  delete t.props.source;
  t.props.query = 'q.learners.kpis';
  page.layout.children.unshift(structuredClone(bar));
  return f;
}
const build = (mutate: (f: any) => void = () => {}) => bundleFor(TENANT, (f) => (withPeriod(f), mutate(f)));
const codes = (mutate: (f: any) => void) => build(mutate).errors.map((e) => `${e.code}:${e.params.target ?? e.params.field ?? ''}`);
const bar = (f: any) => f.pages['page.learners'].layout.children.find((n: any) => n.id === 'period');

test('G7: a filter bar over count tiles validates and is sent with its tiles', () => {
  const { bundle, errors } = build();
  assert.deepEqual(errors, [], 'G7: a period bar over count tiles validates');
  const doc = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc as any;
  const sent = doc.root.children.find((n: any) => n.id === 'period');
  assert.deepEqual(sent?.props.targets, ['kpi_active']);
});

test('G7: a bar over a table and count tiles of one entity validates', () => {
  assert.deepEqual(codes((f) => bar(f).props.targets.push('list')), []);
});

test('G7: only a count tile with its own query is a target, and only of a filter bar or panel', () => {
  // the archived tile reads the page data entry, which other blocks share: one tile cannot narrow it
  assert.ok(codes((f) => bar(f).props.targets.push('kpi_remote')).includes('ui.filter.unknown_target:kpi_remote'), 'G7: a tile on a page data entry is no target');
  // a tile over a list query
  const list = codes((f) => {
    const t = f.pages['page.learners'].layout.children.find((n: any) => n.id === 'kpis').children[0];
    t.props.query = 'q.learners.list';
  });
  assert.ok(list.includes('ui.filter.unknown_target:kpi_active'), `G7: a tile over a list query is no target: ${list}`);
  // saved views hold a table's columns and sort too: a tile is not theirs
  const views = codes((f) => (f.pages['page.learners'].layout.children.find((n: any) => n.id === 'views').props.targets = ['kpi_active']));
  assert.ok(views.includes('ui.filter.unknown_target:kpi_active'), `G7: saved views never target a tile: ${views}`);
});

test('G7: a period bar offers only operators the field allows', () => {
  assert.ok(codes((f) => (bar(f).props.fields = [{ field: 'created_at', ops: ['contains'] }])).some((c) => c.startsWith('ui.filter.not_searchable') || c.startsWith('ui.filter.bad_operator')));
});
