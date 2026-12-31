// G-PCL-2: icon-only bottom tabs (`navigation.tabs.labels: false`, each label kept as the tab's accessible name) and a
// count on a nav item's icon (`badge: { query, count }`), drawn like the bell's. The badge's query is a reference:
// the walk drops the badge, not the item, for a role set that may not read it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { createRecordsApi } from '@s4/runtime';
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

test('RULE-COL-023 a to_book badge counts the meetings still to book, of a bookings query only', async () => {
  const errs = (badge: object) => bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.meetings'] = { entity: 'occurrence', kind: 'bookings', fields: ['id', 'title', 'closes_at', 'to_book'] };
    f.cedar.roles.coordinator.queries.push('q.meetings');
    reports(f.navigation).badge = badge;
  }).errors.map((e: any) => `${e.code}:${e.params.kind}`);
  assert.deepEqual(errs({ query: 'q.meetings', count: 'to_book' }), []);
  assert.deepEqual(errs({ query: 'q.cohorts.list', count: 'to_book' }), ['ui.query.wrong_kind:bookings'], 'TO BOOK COUNTS A LIST');
  const was = globalThis.fetch;
  globalThis.fetch = (async () => new Response(JSON.stringify({ items: [{ id: 'a', closes_at: '2027-01-20T10:00:00Z', to_book: true }, { id: 'b', to_book: false }], to_book: 1 }))) as any;
  try {
    const api = createRecordsApi({ tenant: 't', api: 'records', queries: { q: { entity: 'occurrence', kind: 'bookings', fields: ['id', 'closes_at', 'to_book'] } } } as any, ['r'], '', '');
    assert.deepEqual((await api.query('q')).rows[0], { id: 'a', closes_at: '2027-01-20T10:00:00Z', to_book: true, can: {} });
    assert.equal(await badgeText(api as any, { query: 'q', count: 'to_book' }), '1', 'THE BADGE COUNTS WHAT IS BOOKED TOO');
  } finally {
    globalThis.fetch = was;
  }
});
