// G-PCC-PW10: `navigation.user_menu` puts the header's own controls (light/dark, sign out) in one user menu at every
// size, after the menu's pages (a profile); its trigger names the person from a list query of their own record.
// Optional, absent means as before (the menu at the compact size only). Items and the name are references, pruned
// like any route or query; the web shell draws it (native keeps its plain shell, as for the search).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { initials, nameOf } from '../../web/src/shell/user-name.ts';
import { bundleFor, core } from './helpers.ts';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const MENU = { name_from: { query: 'q.me.profile', field: 'display_name' }, items: [{ label: { t: 'nav.me' }, route: 'page.me', icon: 'user' }] };
const withMenu = (menu: any = MENU, more?: (f: any) => void) =>
  bundleFor('northwind-care', (f: any) => {
    f.navigation.user_menu = structuredClone(menu);
    more?.(f);
  });
function nav(o: { roles?: string[]; client?: string; menu?: any; more?: (f: any) => void } = {}) {
  const { bundle, errors } = withMenu(o.menu, o.more);
  assert.deepEqual(errors, []);
  return (compileScreen(bundle, { roles: o.roles ?? ['carer'], size: 'large', client: clientOf(o.client ?? 'web-1'), locale: 'en', route: 'page.me' }).doc as ScreenDoc).nav;
}

test('contract: optional; a name from a query field and up to five pages; closed', () => {
  const base = { format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'help', route: 'page.a' }] };
  assert.ok(Navigation.safeParse(base).success);
  assert.ok(Navigation.safeParse({ ...base, user_menu: {} }).success, 'the controls alone');
  assert.ok(Navigation.safeParse({ ...base, user_menu: { name_from: { query: 'q.me', field: 'display_name' }, items: [{ label: 'Me', route: 'page.me' }] } }).success);
  const six = Array.from({ length: 6 }, () => ({ label: 'Me', route: 'page.me' }));
  assert.ok(!Navigation.safeParse({ ...base, user_menu: { items: six } }).success, 'at most five pages');
  assert.ok(!Navigation.safeParse({ ...base, user_menu: { sizes: ['large'] } }).success, 'closed');
});

test('the web shell gets the menu, its labels resolved; native gets none', () => {
  const n = nav();
  assert.deepEqual(n.user_menu, { name_from: { query: 'q.me.profile', field: 'display_name' }, items: [{ label: n.items.find((i) => i.id === 'me')!.label, route: 'page.me', icon: 'user' }] });
  assert.equal(nav({ client: 'native-1.4' }).user_menu, undefined);
});

test('pruned like references: no name for a role set that may not read the query; no page it may not open', () => {
  const noProfile = (f: any) => (f.cedar.roles.carer.queries = f.cedar.roles.carer.queries.filter((q: string) => q !== 'q.me.profile'));
  assert.deepEqual(nav({ more: noProfile }).user_menu?.name_from, undefined);
  const plan = { ...MENU, items: [...MENU.items, { label: { t: 'nav.planning' }, route: 'page.planning' }] };
  const routes = (roles: string[]) => nav({ roles, menu: plan }).user_menu?.items.map((i) => i.route);
  assert.deepEqual(routes(['coordinator']), ['page.me', 'page.planning']);
  assert.deepEqual(routes(['carer']), ['page.me'], 'a carer may not open the planning page');
});

test('the validator: the name is a field of a list query', () => {
  const codes = (menu: any) => withMenu(menu).errors.map((e) => `${e.code} ${e.params.query ?? ''} ${e.params.field ?? e.params.kind ?? ''}`.trim());
  assert.deepEqual(codes(MENU), []);
  assert.deepEqual(codes({ name_from: { query: 'q.me.profile', field: 'nickname' } }), ['ui.query.unknown_field q.me.profile nickname']);
  assert.deepEqual(codes({ name_from: { query: 'q.inbox', field: 'display_name' } }), ['ui.query.wrong_kind q.inbox list']);
  assert.ok(codes({ name_from: { query: 'q.nope', field: 'display_name' } }).length > 0, 'an unknown query');
});

test('the trigger: the first row names the person, initials of the first and last word', () => {
  assert.equal(nameOf({ rows: [{ display_name: ' Sam Rivera ' }] }, 'display_name'), 'Sam Rivera');
  assert.equal(nameOf({ rows: [] }, 'display_name'), undefined, 'no row');
  assert.equal(nameOf({ rows: [{ display_name: 3 }] }, 'display_name'), undefined, 'not text');
  assert.equal(nameOf({ rows: [], error: { code: 'access.query_denied' } }, 'display_name'), undefined, 'a refused read');
  assert.deepEqual(['Sam Rivera', 'Ann Marie Doe', 'cher', 'Élodie Ñúñez'].map(initials), ['SR', 'AD', 'C', 'ÉÑ']);
});
