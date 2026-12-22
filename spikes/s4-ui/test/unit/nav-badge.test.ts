// G-PCL-2: icon-only bottom tabs (`navigation.tabs.labels: false`, each label kept as the tab's accessible name) and a
// count on a nav item's icon (`badge: { query, count }`), drawn like the bell's. The badge's query is a reference:
// the walk drops the badge, not the item, for a role set that may not read it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { badgeAtEnd, badgeName, badgeText } from '../../web/src/shell/nav-badge.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const navOf = (b: any, roles: string[], size: string) => (compileScreen(b.bundle, { roles, size, client: web, locale: 'en', route: 'page.home' } as any).doc as any).nav;
const withNav = (fn: (nav: any) => void) => bundleFor(TENANT, (f: any) => fn(f.navigation));
const reports = (nav: any) => nav.items.find((i: any) => i.id === 'reports');

test('G-PCL-2 tabs labels false: icon-only bottom tabs, other patterns keep their labels', () => {
  const b = withNav((n) => (n.tabs = { labels: false }));
  assert.deepEqual(b.errors, []);
  assert.equal(navOf(b, ['coordinator'], 'compact').tab_labels, false, 'PCL-2: BOTTOM TABS DRAW ICONS ONLY');
  assert.equal(navOf(b, ['coordinator'], 'expanded').tab_labels, undefined, 'a sidebar keeps its labels');
  assert.equal(navOf(withNav(() => {}), ['coordinator'], 'compact').tab_labels, undefined, 'without it, labelled tabs');
});

test('G-PCL-2 a nav badge is carried with its count kind, and dropped (not the item) for a role that may not read it', () => {
  const b = withNav((n) => (reports(n).badge = { query: 'q.cohorts.list' }));
  assert.deepEqual(b.errors, []);
  assert.deepEqual(reports(navOf(b, ['coordinator'], 'compact')).badge, { query: 'q.cohorts.list', count: 'total' }, 'PCL-2: THE BADGE REACHES THE DOC');
  const tutor = reports(navOf(b, ['tutor'], 'compact'));
  assert.ok(tutor, 'the item stays');
  assert.equal(tutor.badge, undefined, 'PCL-2: NO BADGE WITHOUT ITS QUERY');
});

test('G-PCL-2 an unread badge counts an inbox query, a total badge any other', () => {
  const kinds = (badge: object) => withNav((n) => (reports(n).badge = badge)).errors.map((e: any) => `${e.code}:${e.params.kind}`);
  assert.deepEqual(kinds({ query: 'q.inbox', count: 'unread' }), []);
  assert.deepEqual(kinds({ query: 'q.cohorts.list', count: 'unread' }), ['ui.query.wrong_kind:inbox'], 'PCL-2: UNREAD NEEDS AN INBOX');
  assert.deepEqual(kinds({ query: 'q.inbox' }), ['ui.query.wrong_kind:list']);
  assert.ok(withNav((n) => (reports(n).badge = { query: 'q.nowhere' })).errors.length > 0, 'an unknown query is refused');
});

test('G-PCL-2 badge text: a total or the unread messages, nothing at 0 or on a failed read; the name carries it', async () => {
  const api = (total: unknown, items: { read: boolean }[] = [], more = false) => ({
    query: async () => (total === 'error' ? { error: 'denied' } : { rows: [], total }),
    inbox: async () => ({ items, more }) as any,
  });
  assert.equal(await badgeText(api(7), { query: 'q', count: 'total' }), '7', 'PCL-2: THE TOTAL ON THE ICON');
  assert.equal(await badgeText(api(0), { query: 'q', count: 'total' }), '');
  assert.equal(await badgeText(api(150), { query: 'q', count: 'total' }), '99+');
  assert.equal(await badgeText(api('error'), { query: 'q', count: 'total' }), '', 'a failed read shows nothing');
  assert.equal(await badgeText(api(0, [{ read: false }, { read: true }, { read: false }]), { query: 'q', count: 'unread' }), '2', 'PCL-2: UNREAD MESSAGES COUNTED');
  assert.equal(badgeName('Reports', '7', '{label}, {n}'), 'Reports, 7');
  assert.equal(badgeName('Reports', '', '{label}, {n}'), 'Reports', 'no count, the label alone');
});

test('G-PCL-12: a count sits at the end of a sidebar row, on the icon in a rail and in tabs', () => {
  assert.deepEqual(['sidebar', 'rail', 'bottom-tabs'].map(badgeAtEnd), [true, false, false]);
});
