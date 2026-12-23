// G-PCC-PW11: the shell's mode switch marks the mode the open page belongs to, not only on the mode's own route. A
// navigation item names its modes (`contexts`, the switch options' ids); a page no item names keeps the mode last
// chosen in this tab. The validator refuses a context that names no mode.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { currentMode, keepMode, lastMode, type ModeItem, type ModeOption } from '../../web/src/blocks/mode-switch/logic.ts';
import { bundleFor, core } from './helpers.ts';

const web = core.clients.find((c) => c.id === 'web-1')!;
const SWITCH = {
  label: 'Mode',
  options: [
    { id: 'in_person', label: 'In person', route: 'page.sessions' },
    { id: 'remote', label: 'Remote', route: 'page.calendar' },
  ],
};
const withModes = (contexts: Record<string, string[]>, sw: any = SWITCH) =>
  bundleFor('oakridge-tutoring', (f: any) => {
    if (sw) f.navigation.mode_switch = structuredClone(sw);
    for (const it of f.navigation.items) if (contexts[it.id]) it.contexts = contexts[it.id];
  });

const OPTIONS: ModeOption[] = SWITCH.options;
const ITEMS: ModeItem[] = [
  { route: 'page.sessions', contexts: ['in_person'] },
  { route: 'page.reports', contexts: ['in_person'] },
  { route: 'page.learners', contexts: ['remote'] },
  { route: 'page.cohorts', contexts: ['in_person', 'remote'] },
  { route: 'page.settings' },
];
const mode = (route: string, last?: string, params: Record<string, string> = {}) => currentMode(OPTIONS, route, params, (o) => o.args ?? {}, ITEMS, last);

test('the mode of the open page: its own route first, then the one mode its items name', () => {
  assert.deepEqual(mode('page.calendar'), { index: 1, fixed: true }, "the mode's own route, as before");
  assert.deepEqual(mode('page.reports'), { index: 0, fixed: true }, 'a page of one mode marks that mode');
  assert.deepEqual(mode('page.learners', 'in_person'), { index: 1, fixed: true }, 'the page wins over the memory');
});

test('a page of both modes, or of none, keeps the mode last chosen; a page of the other mode does not', () => {
  assert.deepEqual(mode('page.cohorts', 'remote'), { index: 1, fixed: false });
  assert.deepEqual(mode('page.cohorts'), { index: -1, fixed: false }, 'both modes, none chosen: none marked');
  assert.deepEqual(mode('page.settings', 'remote'), { index: 1, fixed: false }, 'an item without contexts');
  assert.deepEqual(mode('page.detail', 'in_person'), { index: 0, fixed: false }, 'a page no item names');
  assert.deepEqual(mode('page.detail', 'gone'), { index: -1, fixed: false }, 'a remembered mode no longer offered');
  const two = currentMode(OPTIONS, 'page.x', {}, () => ({}), [{ route: 'page.x', contexts: ['in_person'] }, { route: 'page.x', contexts: ['remote'] }], 'remote');
  assert.deepEqual(two, { index: 1, fixed: false }, 'two items for one page: both modes, the memory decides');
});

test('options without ids: only their own routes mark them, as before', () => {
  const bare = OPTIONS.map(({ id: _id, ...o }) => o);
  assert.deepEqual(currentMode(bare, 'page.reports', {}, () => ({}), ITEMS, 'in_person'), { index: -1, fixed: false });
  assert.deepEqual(currentMode(bare, 'page.sessions', {}, () => ({}), ITEMS, undefined), { index: 0, fixed: true });
});

test('the last mode is kept for the tab, per switch', () => {
  keepMode('shell-mode-switch', 'remote');
  assert.equal(lastMode('shell-mode-switch'), 'remote');
  keepMode('shell-mode-switch', undefined);
  assert.equal(lastMode('shell-mode-switch'), 'remote', 'nothing to keep leaves it');
  keepMode('modes', 'in_person');
  assert.equal(lastMode('shell-mode-switch'), 'remote', "a block's switch keeps its own");
  assert.equal(lastMode('modes'), 'in_person');
});

test('contract: an item names one to five modes, an option an id', () => {
  const base = { format: 'ui/1', id: 'n', pattern: {}, mode_switch: SWITCH, items: [{ id: 'a', label: 'A', icon: 'help', route: 'page.a', contexts: ['remote'] }] };
  assert.ok(Navigation.safeParse(base).success);
  assert.ok(!Navigation.safeParse({ ...base, items: [{ ...base.items[0], contexts: [] }] }).success, 'no empty list');
  assert.ok(!Navigation.safeParse({ ...base, items: [{ ...base.items[0], contexts: ['Remote'] }] }).success, 'ids are lower snake case');
});

test('the compiler sends the contexts and the option ids', () => {
  const { bundle, errors } = withModes({ reports: ['in_person'], learners: ['remote'] });
  assert.deepEqual(errors, []);
  const nav = (compileScreen(bundle, { roles: ['coordinator'], size: 'expanded', client: web, locale: 'en', route: 'page.reports' }).doc as ScreenDoc).nav;
  assert.deepEqual(nav.mode_switch?.options.map((o) => o.id), ['in_person', 'remote']);
  const named = Object.fromEntries([...nav.items, ...nav.more].map((i) => [i.id, i.contexts]));
  assert.deepEqual([named.reports, named.learners, named.sessions], [['in_person'], ['remote'], undefined]);
});

test('the validator refuses a context that names no mode, and a mode id given twice', () => {
  const codes = (e: { code: string; params?: any }[]) => e.map((x) => `${x.code} ${x.params?.node} ${x.params?.mode}`);
  assert.deepEqual(codes(withModes({ reports: ['hybrid'] }).errors), ['ui.nav.unknown_mode nav.reports hybrid']);
  assert.deepEqual(codes(withModes({ reports: ['remote'] }, null).errors), ['ui.nav.unknown_mode nav.reports remote'], 'contexts without a switch');
  const twice = { ...SWITCH, options: [SWITCH.options[0], { ...SWITCH.options[1], id: 'in_person' }] };
  assert.deepEqual(codes(withModes({}, twice).errors), ['ui.nav.duplicate_mode nav.mode_switch in_person']);
});
