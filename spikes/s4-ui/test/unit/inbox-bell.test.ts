// The shell's inbox bell (k-kb-inbox-bell): `navigation.bell` names an inbox query and the page that lists the
// messages. Optional, absent means as before. Both are references: a role set that may not read the query or open the
// route gets no bell; a client that does not draw inbox@1 gets none either (native keeps its plain shell, as for the
// search). The count is the inbox read model's unread messages, shown by the inbox block's badge rule.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadTenant } from '@s4/compiler';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { createMockApi } from '@s4/runtime';
import { bellState } from '../../web/src/shell/bell.ts';
import { bundleFor, core } from './helpers.ts';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
function compiled(patch?: (f: any) => void, o: { roles?: string[]; client?: string; locale?: string } = {}) {
  const { bundle, errors } = bundleFor('northwind-care', patch);
  assert.deepEqual(errors, []);
  return compileScreen(bundle, { roles: o.roles ?? ['carer'], size: 'large', client: clientOf(o.client ?? 'web-1'), locale: o.locale ?? 'en', route: 'page.me' }).doc as ScreenDoc;
}
const codes = (patch: (f: any) => void) => bundleFor('northwind-care', patch).errors.map((e) => `${e.code}:${e.params.node ?? ''}`);

test('props: optional; a query and a route, args and a label optional; nothing else', () => {
  const nav = { format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'help', route: 'page.a' }] };
  assert.ok(Navigation.safeParse(nav).success);
  assert.ok(Navigation.safeParse({ ...nav, bell: { query: 'q.inbox', route: 'page.me' } }).success);
  assert.ok(Navigation.safeParse({ ...nav, bell: { query: 'q.inbox', route: 'page.me', args: { tab: '"inbox"' }, label: 'Messages' } }).success);
  assert.ok(!Navigation.safeParse({ ...nav, bell: { query: 'q.inbox' } }).success);
  assert.ok(!Navigation.safeParse({ ...nav, bell: { query: 'q.inbox', route: 'page.me', count: 3 } }).success);
});

test('the web client gets the bell for a role set that may read the inbox query and open its page', () => {
  assert.deepEqual(compiled().nav.bell, { query: 'q.inbox', route: 'page.me' });
  assert.deepEqual(compiled(undefined, { roles: ['coordinator'] }).nav.bell, { query: 'q.inbox', route: 'page.me' });
  // a label is localised like every navigation label
  assert.equal(compiled((f) => (f.navigation.bell.label = { t: 'nav.me' }), { locale: 'fr' }).nav.bell?.label, compiled(undefined, { locale: 'fr' }).nav.items.find((i) => i.id === 'me')?.label);
});

test('a role set that may not read the inbox query gets no bell, and the rest of its navigation is unchanged', () => {
  const noInbox = (f: any) => (f.cedar.roles.carer.queries = f.cedar.roles.carer.queries.filter((q: string) => q !== 'q.inbox'));
  const without = compiled(noInbox);
  assert.equal(without.nav.bell, undefined);
  const { bell: _, ...rest } = compiled().nav;
  assert.deepEqual(without.nav, rest);
});

test('a role set that may not open the bell route gets no bell', () => {
  // the planning page needs a query the carer may not read: its route is pruned for the carer, and the bell with it
  const toPlanning = (f: any) => (f.navigation.bell.route = 'page.planning');
  assert.equal(compiled(toPlanning).nav.bell, undefined);
  assert.deepEqual(compiled(toPlanning, { roles: ['coordinator'] }).nav.bell, { query: 'q.inbox', route: 'page.planning' });
});

test('a client that does not draw inbox@1 gets no bell (native keeps its plain shell)', () => {
  const native = core.clients.filter((c) => !c.blocks.includes('inbox@1')).map((c) => [c.id, compiled(undefined, { client: c.id })] as const).filter(([, d]) => (d as any).kind === 'screen');
  assert.ok(native.some(([id]) => id === 'native-1.4'), 'native-1.4 compiles this page');
  for (const [id, d] of native) assert.equal(d.nav.bell, undefined, id);
});

test('the validator: the bell query must be an inbox query, and its query and route must exist', () => {
  assert.ok(codes((f) => (f.navigation.bell.query = 'q.occurrences.mine_today')).includes('ui.query.wrong_kind:nav.bell'));
  assert.ok(codes((f) => (f.navigation.bell.route = 'page.nowhere')).some((c) => c.startsWith('ui.ref.unknown_route')));
  assert.ok(codes((f) => (f.navigation.bell.query = 'q.nowhere')).some((c) => c.startsWith('ui.ref.unknown_query')));
});

test('the bell counts the unread messages of the inbox read model, with the inbox badge rule', async () => {
  const name = (r: any) => bellState(r, 'Inbox', '{label}, {n} unread');
  assert.deepEqual(name(null), { badge: '', name: 'Inbox' });
  assert.deepEqual(name({ error: { code: 'access.query_denied', params: {} } }), { badge: '', name: 'Inbox' });
  const msg = (id: string, read: boolean) => ({ id, read });
  assert.deepEqual(name({ items: [msg('a', false), msg('b', true), msg('c', false)], more: false }), { badge: '2', name: 'Inbox, 2 unread' });
  assert.deepEqual(name({ items: [msg('a', false)], more: true }), { badge: '1+', name: 'Inbox, 1+ unread' });
  assert.deepEqual(name({ items: Array.from({ length: 120 }, (_, i) => msg(String(i), false)), more: false }).badge, '99+');
  assert.deepEqual(name({ items: [msg('b', true)], more: false }), { badge: '', name: 'Inbox' });
  // through the mock API, as the shell reads it: the fixture's two unread messages
  const f = loadTenant('northwind-care');
  const api = createMockApi({ tenant: 'northwind-care', commands: [], cedar: f.cedar, rows: f.data } as any, ['carer']) as any;
  assert.equal(bellState(await api.inbox('q.inbox', { unread: true }), 'Inbox', '{label}, {n} unread').badge, '2');
});
