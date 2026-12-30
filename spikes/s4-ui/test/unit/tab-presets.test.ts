// G64: tabs as filter presets over one table. The page runs and counts one query whatever the number of tabs; each
// preset's filter is held to the list's filter contract; the active preset (in the address) is ANDed with the table's
// other filters. test/tab-presets.ts adds the strip to oakridge's sessions page.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadTenant, pageQueries } from '@s4/compiler';
import { activePreset, presetState, stateKey, tableFilter } from '@s4/runtime';
import { addKindTabs, KIND_PRESETS } from '../tab-presets.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const build = (mutate?: (f: any) => void) => bundleFor(TENANT, (f) => (addKindTabs(f), mutate?.(f)));
const codes = (mutate: (f: any) => void) => build(mutate).errors.map((e) => `${e.code}:${e.params.field ?? e.params.target ?? e.params.count ?? ''}`);
const tabsOf = (f: any) => f.pages['page.sessions'].layout.children.find((n: any) => n.id === 'kinds');

test('G64: a page with N preset tabs counts one query for its table', () => {
  const plain = structuredClone(loadTenant(TENANT)).pages['page.sessions'];
  const before = pageQueries(plain).page;
  const twelve = Array.from({ length: 12 }, (_, i) => ({ id: `k${i}`, label: `K${i}`, where: { field: 'kind', op: 'eq', value: 'tutorial' } }));
  const files: any = addKindTabs(structuredClone(loadTenant(TENANT)), twelve);
  assert.equal(pageQueries(files.pages['page.sessions']).page, before, 'G64: preset tabs add no query to the page');
  // the same twelve tabs each holding the table would count twelve
  const perTab: any = structuredClone(loadTenant(TENANT));
  const list = perTab.pages['page.sessions'].layout.children.find((n: any) => n.id === 'list');
  perTab.pages['page.sessions'].layout.children.push({ type: 'tabs', id: 'x', tabs: twelve.map((t) => ({ id: t.id, label: t.label, children: [{ ...structuredClone(list), id: `l_${t.id}` }] })) });
  assert.equal(pageQueries(perTab.pages['page.sessions']).page, before + 12);
  assert.deepEqual(build().errors, [], 'G64: the kind tabs validate');
});

test('G64: the compiled page carries the presets over its one tab', () => {
  const doc = compileScreen(build().bundle, { roles: ['coordinator'], size: 'expanded', client: web, locale: 'en', route: 'page.sessions' }).doc as any;
  const tabs = doc.root.children.find((n: any) => n.id === 'kinds');
  assert.equal(tabs.type, 'tabs');
  assert.equal(tabs.tabs.length, 1);
  assert.deepEqual(tabs.presets.items.map((p: any) => p.id), KIND_PRESETS.map((p) => p.id));
  assert.deepEqual(tabs.presets.items[2].where, { field: 'kind', op: 'eq', value: 'meeting' });
  assert.equal(tabs.presets.target, 'list');
});

test('G64: a preset filters only by what the list contract allows, on a table of the tab', () => {
  assert.ok(codes((f) => (tabsOf(f).presets.items[1].where = { field: 'title', op: 'eq', value: 'x' })).includes('ui.filter.bad_operator:title'), 'G64: a preset operator is one the list allows');
  assert.ok(codes((f) => (tabsOf(f).presets.items[1].where = { field: 'notes', op: 'eq', value: 'x' })).includes('ui.filter.not_filterable:notes'), 'G64: a preset field is filterable');
  assert.ok(codes((f) => (tabsOf(f).presets.target = 'nowhere')).includes('ui.filter.unknown_target:nowhere'), 'G64: the target is a table of the tab');
  assert.ok(codes((f) => tabsOf(f).tabs.push({ id: 'more', label: 'More', children: [{ type: 'block', id: 'n', block: 'notice@1', props: { label: 'x' } }] })).includes('ui.tabs.presets_one_tab:2'), 'G64: preset tabs hold one tab');
});

test('G64: the active preset comes from the address and is ANDed with the bar, never in its place', () => {
  const presets = { target: 'list', items: KIND_PRESETS } as any;
  assert.equal(activePreset(presets, 'kinds', {}).id, 'all');
  assert.equal(activePreset(presets, 'kinds', { kinds: 'meetings' }).id, 'meetings', 'G64: the address names the active preset');
  assert.equal(activePreset(presets, 'kinds', { kinds: 'gone' }).id, 'all');
  const key = stateKey.filter('list');
  const bar = JSON.stringify({ field: 'status', op: 'eq', value: 'planned' });
  const s = presetState(presets, presets.items[2], { [key]: bar, other: 'x' });
  assert.equal(s[key], bar, 'G64: the bar keeps its own filter (a bar in the tab never reads the preset back)');
  assert.deepEqual(JSON.parse(tableFilter(s, 'list')), { and: [{ field: 'kind', op: 'eq', value: 'meeting' }, { field: 'status', op: 'eq', value: 'planned' }] }, 'G64: the table sends the preset ANDed with the bar filter');
  assert.equal(s.other, 'x');
  assert.equal(s[stateKey.tab('list')], presets.items[2].label, 'THE TAB IS NAMED for the exported file');
  assert.equal(tableFilter(presetState(presets, presets.items[0], s), 'list'), bar, 'G64: the all tab leaves the bar filter alone');
});
