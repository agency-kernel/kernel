// Menu groups that open and close (KB item 4): which sidebar groups are open, from the navigation's `collapsed`, the
// current page and the reader's choices; the compiled navigation carries `collapsed`; every catalogue case holds.
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation } from '@s4/schema';
import { currentGroup, groupOpen, onPage, toggleGroup, type NavGroup } from '../../web/src/shell/groups.ts';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');

const cat = parse(readFileSync(join(SPIKE, 'web/src/shell/groups.examples.yaml'), 'utf8'));
const items = cat.items;
const groups: NavGroup[] = cat.groups;
const openOf = (current: string, choices: Record<string, boolean>) => groups.filter((g) => groupOpen(g, items, current, choices)).map((g) => g.id);

test('every catalogue case holds', () => {
  assert.ok(cat.cases.length >= 4);
  for (const c of cat.cases) {
    const choices = c.next ? onPage(c.choices, items, c.next) : c.choices;
    if (c.next) assert.deepEqual(choices, c.after_page, `${c.id}: choices after the page`);
    assert.deepEqual(openOf(c.next ?? c.current, choices), c.open, c.id);
  }
});

test('props: `collapsed` stays optional and boolean; groups stay optional', () => {
  const nav = (g: unknown) => Navigation.safeParse({ format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'calendar', route: 'page.a', group: 'g' }], groups: g });
  assert.ok(nav(undefined).success);
  assert.ok(nav([{ id: 'g', label: 'G' }]).success);
  assert.ok(nav([{ id: 'g', label: 'G', collapsed: true }]).success);
  assert.ok(!nav([{ id: 'g', label: 'G', collapsed: 'yes' }]).success);
});

test('a collapsed group starts closed; the group of the current page is open', () => {
  assert.deepEqual(openOf('page.planning', {}), ['setup'], 'a group marked collapsed starts closed');
  assert.deepEqual(openOf('page.invoices', {}), ['setup', 'finance'], 'the group holding the current page is open');
  assert.equal(currentGroup(items, 'page.planning'), undefined, 'an ungrouped page has no group');
});

test("the reader's button press toggles; a later page in that group opens it again", () => {
  const finance = groups[1];
  let c = toggleGroup({}, finance, items, 'page.planning');
  assert.deepEqual(c, { finance: true }, 'press opens a closed group');
  c = toggleGroup(c, finance, items, 'page.invoices');
  assert.deepEqual(openOf('page.invoices', c), ['setup'], 'press closes even the current page group');
  assert.deepEqual(openOf('page.analytics', onPage(c, items, 'page.analytics')), ['setup', 'finance'], 'a new page in that group opens it');
  assert.deepEqual(onPage({ setup: false }, items, 'page.planning'), { setup: false }, 'an ungrouped page changes nothing');
});

test('the compiled navigation sends `collapsed` and only the groups this role set sees', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('brightpath');
  assert.deepEqual(errors, []);
  const navOf = (roles: string[]) => (compileScreen(bundle, { roles, size: 'expanded', client: web, locale: 'en', route: 'page.planning' }).doc as any).nav;
  assert.deepEqual(navOf(['planner', 'finance']).groups, [{ id: 'setup', label: 'Setup' }, { id: 'finance', label: 'Finance', collapsed: true }]);
  assert.deepEqual(navOf(['tutor']).groups, [], 'no group without an item this role set sees');
});
