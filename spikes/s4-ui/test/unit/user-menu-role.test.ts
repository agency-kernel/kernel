// G-PCC #380 (k-user-menu-role): the user menu names the reader's roles in plain words beside their name. The menu
// declares a label per role (`roles`); the document, compiled for one role set, carries the labels of that set's
// roles in the order declared, localised; a menu with no `roles` sends none. Once roles are named every tenant role
// is, each in a few plain words in every language; a label for a role the tenant does not declare is refused.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const ROLES = { coordinator: 'Coordinator', carer: { t: 'kresp.role.carer' } };
const MENU = { name_from: { query: 'q.me.profile', field: 'display_name' }, items: [{ label: { t: 'nav.me' }, route: 'page.me', icon: 'user' }], roles: { labels: ROLES } };
const built = (menu: any = MENU) =>
  bundleFor('northwind-care', (f: any) => {
    f.navigation.user_menu = structuredClone(menu);
    for (const [locale, text] of [['en', 'Carer'], ['fr', 'Aidant']]) (f.i18n[locale] ??= {})['kresp.role.carer'] = text;
  });
const role = (roles: string[], o: { menu?: any; locale?: string; client?: string } = {}) => {
  const { bundle, errors } = built(o.menu);
  assert.deepEqual(errors, []);
  return (compileScreen(bundle, { roles, size: 'large', client: clientOf(o.client ?? 'web-1'), locale: o.locale ?? 'en', route: 'page.me' }).doc as ScreenDoc).nav.user_menu?.role;
};

test('USER MENU ROLE: the contract takes a label per role, closed', () => {
  const base = { format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'help', route: 'page.a' }] };
  assert.ok(Navigation.safeParse({ ...base, user_menu: { roles: { labels: ROLES } } }).success);
  assert.ok(!Navigation.safeParse({ ...base, user_menu: { roles: { labels: { carer: 3 } } } }).success, 'a label, not a number');
});

test('USER MENU ROLE: the document names the reader’s own roles, in the order declared, localised', () => {
  assert.equal(role(['coordinator']), 'Coordinator', 'THE MENU NAMES THE READER ROLE');
  assert.equal(role(['carer']), 'Carer', 'A LABEL KEY IS LOCALISED');
  assert.equal(role(['carer'], { locale: 'fr' }), 'Aidant');
  assert.equal(role(['carer', 'coordinator']), 'Coordinator, Carer', 'TWO ROLES IN THE DECLARED ORDER');
  assert.equal(role(['carer'], { menu: { name_from: MENU.name_from, items: MENU.items } }), undefined, 'no roles declared: as before');
  assert.equal(role(['carer'], { client: 'native-1.4' }), undefined, 'native keeps its plain shell');
});

const refused = (roles: object, code: string, role: string) => built({ ...MENU, roles: { labels: roles } }).errors.some((e) => e.code === code && e.params.role === role);

test('USER MENU ROLE: a label for a role the tenant does not declare is refused', () => {
  assert.ok(refused({ ...ROLES, auditor: 'Auditor' }, 'ui.user_menu.unknown_role', 'auditor'), 'AN UNKNOWN ROLE IS REFUSED');
});

test('USER MENU ROLE: once roles are named, every role is, in a few plain words in every language', () => {
  // a carer who is also a coordinator would read "Carer" alone
  assert.ok(refused({ carer: 'Carer' }, 'ui.user_menu.role_unlabelled', 'coordinator'), 'EVERY ROLE IS NAMED');
  assert.ok(refused({ ...ROLES, coordinator: ' ' }, 'ui.user_menu.role_label_length', 'coordinator'), 'AN EMPTY ROLE LABEL IS REFUSED');
  assert.ok(refused({ ...ROLES, coordinator: 'x'.repeat(21) }, 'ui.user_menu.role_label_length', 'coordinator'), 'A LONG ROLE LABEL IS REFUSED');
  assert.ok(!refused({ ...ROLES, coordinator: 'x'.repeat(20) }, 'ui.user_menu.role_label_length', 'coordinator'), 'twenty characters fit');
  // a label key is measured in each language
  const long = bundleFor('northwind-care', (f: any) => {
    f.navigation.user_menu = structuredClone(MENU);
    f.i18n.en['kresp.role.carer'] = 'Carer';
    f.i18n.fr['kresp.role.carer'] = 'Aidant ou aidante à domicile, de nuit';
  }).errors;
  assert.ok(long.some((e) => e.code === 'ui.user_menu.role_label_length' && e.params.locale === 'fr'), 'A LONG TRANSLATION IS REFUSED');
});
