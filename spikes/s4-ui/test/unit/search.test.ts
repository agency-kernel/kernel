// The shell's search (KB item 2, Mod+K): the `search` props of the navigation, the key that opens it, what matches,
// the hits, and above all that a record source reaches only a role set that may read its query and open its route.
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { Navigation, Search, SEARCH_MAX_DETAILS, SEARCH_MAX_SOURCES } from '@s4/schema';
import { fold, isMac, isSearchKey, matches, moveActive, navHits, rowHits, SEARCH_HITS } from '../../web/src/shell/search.ts';
import { bundleFor, core } from './helpers.ts';

const web = core.clients.find((c) => c.id === 'web-1')!;
const src = (id: string, more: object = {}) => ({ id, label: { t: 'x' }, query: 'q.a', label_field: 'title', route: 'page.a', ...more });
const navOf = (roles: string[], patch?: (f: any) => void, locale = 'en') => {
  const { bundle, errors } = bundleFor('northwind-care', patch);
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles, size: 'expanded', client: web, locale, route: 'page.me' }).doc;
  return doc;
};

test('props: optional; up to 6 sources; each names a query, a field, a route; nothing else is taken', () => {
  assert.equal(SEARCH_MAX_SOURCES, 6);
  assert.ok(Search.safeParse({}).success, 'navigation items only');
  assert.ok(Search.safeParse({ sources: [src('a'), src('b', { arg: 'visit' })] }).success);
  assert.ok(Search.safeParse({ sources: [1, 2, 3, 4, 5, 6].map((i) => src(`s${i}`)) }).success);
  assert.equal(Search.safeParse({ sources: [1, 2, 3, 4, 5, 6, 7].map((i) => src(`s${i}`)) }).success, false);
  assert.equal(Search.safeParse({ sources: [src('a', { label_field: 'Title; drop' })] }).success, false);
  assert.equal(Search.safeParse({ sources: [src('a', { fields: ['x'] })] }).success, false);
  assert.equal(SEARCH_MAX_DETAILS, 3);
  assert.ok(Search.safeParse({ sources: [src('a', { details: ['role', 'site_label', 'city'] })] }).success);
  for (const details of [[], ['a', 'b', 'c', 'd'], ['Role; drop'], 'role']) assert.equal(Search.safeParse({ sources: [src('a', { details })] }).success, false, String(details));
  assert.equal(Search.safeParse({ sources: [{ id: 'a', label: { t: 'x' }, label_field: 'title', route: 'page.a' }] }).success, false);
  const nav = { format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: { t: 'x' }, icon: 'help', route: 'page.a' }] };
  assert.ok(Navigation.safeParse(nav).success, 'an existing navigation without search is unchanged');
  assert.ok(Navigation.safeParse({ ...nav, search: { sources: [src('a')] } }).success);
});

test('Mod+K: Cmd on Apple platforms, Ctrl elsewhere, never with Alt', () => {
  const k = (o: object) => ({ key: 'k', metaKey: false, ctrlKey: false, altKey: false, ...o });
  assert.ok(isSearchKey(k({ ctrlKey: true }), false));
  assert.ok(isSearchKey(k({ key: 'K', ctrlKey: true, shiftKey: true }), false));
  assert.equal(isSearchKey(k({ metaKey: true }), false), false);
  assert.ok(isSearchKey(k({ metaKey: true }), true));
  assert.equal(isSearchKey(k({ ctrlKey: true }), true), false);
  assert.equal(isSearchKey(k({ ctrlKey: true, altKey: true }), false), false);
  assert.equal(isSearchKey(k({ key: 'j', ctrlKey: true }), false), false);
  assert.ok(isMac('MacIntel') && isMac('iPhone') && !isMac('Linux x86_64') && !isMac('Win32'));
});

test('matching ignores case and accents; hits per group are capped; arrows wrap', () => {
  assert.equal(fold('  École '), 'ecole');
  assert.ok(matches('Réunion d’équipe', 'reunion'));
  assert.ok(matches('Anything', ''), 'an empty text lists everything');
  assert.equal(matches('Planning', 'team'), false);
  const items = [
    { id: 'a', label: 'Planning', icon: 'x', route: 'page.planning' },
    { id: 'b', label: 'Current visit', icon: 'x', route: 'page.visit', args: { id: '"v2"' } },
    { id: 'c', label: 'Help', icon: 'x', href: 'https://help.example.test' },
  ];
  assert.deepEqual(navHits(items, ''), [
    { key: 'nav:a', label: 'Planning', route: 'page.planning', args: {} },
    { key: 'nav:b', label: 'Current visit', route: 'page.visit', args: { id: 'v2' } },
  ], 'an outside link is not a page; CEL string quotes are gone');
  const source = { id: 's', label: 'S', query: 'q', label_field: 'title', route: 'page.visit', arg: 'visit' };
  const rows = [{ id: 'v1', title: 'Morning care' }, { id: 7, title: 'Lunch' }, { id: 'v3' }, { title: 'No id' }, ...Array.from({ length: 9 }, (_, i) => ({ id: `m${i}`, title: `More ${i}` }))];
  assert.deepEqual(rowHits(rows, source, 'lunch'), [{ key: 's:7', label: 'Lunch', route: 'page.visit', args: { visit: '7' } }]);
  assert.equal(rowHits(rows, source, '').length, SEARCH_HITS);
  assert.ok(rowHits(rows, source, '').every((h) => h.label), 'a row without a label or id is never an empty line');
  assert.equal(moveActive(-1, 1, 3), 0);
  assert.equal(moveActive(-1, -1, 3), 2);
  assert.equal(moveActive(2, 1, 3), 0);
  assert.equal(moveActive(0, -1, 3), 2);
  assert.equal(moveActive(0, 1, 0), -1);
});

test('a source reaches only a role set that may read its query (Cedar, through the generic walk)', () => {
  const ids = (doc: any) => (doc.nav.search?.sources ?? []).map((s: any) => s.id);
  assert.deepEqual(ids(navOf(['carer'])), ['my_visits']);
  assert.deepEqual(ids(navOf(['coordinator'])), ['all_visits']);
  assert.deepEqual(ids(navOf(['carer', 'coordinator'])), ['my_visits', 'all_visits']);
  const carer = navOf(['carer']);
  assert.ok(!JSON.stringify(carer.nav).includes('q.occurrences.range'), 'the other source\'s query is not in the document');
  assert.deepEqual(carer.nav.search.sources[0], { id: 'my_visits', label: 'My visits today', query: 'q.occurrences.mine_today', label_field: 'title', route: 'page.visit', arg: 'id' });
  // the carer loses the query: the source goes, the search (the pages) stays
  const lost = navOf(['carer'], (f: any) => (f.cedar.roles.carer.queries = f.cedar.roles.carer.queries.filter((q: string) => q !== 'q.occurrences.mine_today')));
  assert.deepEqual(lost.nav.search, { sources: [] });
  assert.ok(!JSON.stringify(lost.nav).includes('q.occurrences.mine_today'));
});

test('a source whose route this role set cannot open is gone too', () => {
  // the carer may read the query but not open the coordinators' planning page: the hits could open nothing
  const doc = navOf(['carer'], (f: any) => (f.navigation.search.sources[0].route = 'page.planning'));
  assert.deepEqual(doc.nav.search, { sources: [] });
  assert.deepEqual(navOf(['coordinator'], (f: any) => (f.navigation.search.sources[1].route = 'page.planning')).nav.search.sources.map((s: any) => s.route), ['page.planning']);
});

test('no search declared: none in the document; declared: its texts reach the page in the reader\'s language', () => {
  const none = navOf(['carer'], (f: any) => delete f.navigation.search);
  assert.equal(none.nav.search, undefined);
  assert.equal(none.strings['shell.search.open'], 'Search', 'shell texts reach every page (runtime families)');
  const fr = navOf(['coordinator'], undefined, 'fr');
  assert.equal(fr.nav.search.sources[0].label, 'Toutes les visites');
  assert.equal(fr.strings['shell.search.title'], 'Rechercher des pages et des fiches');
  assert.equal(fr.strings['shell.search.none'], 'Aucun résultat.');
});

test('beside a name: the details its row holds, worded, never searched; a hidden or empty one leaves no gap', () => {
  const source = { id: 's', label: 'S', query: 'q', label_field: 'name', details: ['role', 'site_label'], route: 'page.p', arg: 'id' };
  const say = (f: string, v: unknown) => (v === null || v === '' || String(v) === '' ? '—' : f === 'role' ? 'Coordinator' : String(v)); // a dash, as the app words an empty value
  const rows = [
    { id: 'a', name: 'Sam', role: 'coordinator', site_label: 'North' },
    { id: 'b', name: 'Zoe', role: null, site_label: 'South' },
    { id: 'c', name: 'Lea', role: '', site_label: [] },
    { id: 'd', name: 'North', site_label: 'North' },
  ];
  assert.deepEqual(rowHits(rows, source, '', say).map((h) => h.details), [['Coordinator', 'North'], ['South'], undefined, undefined]);
  assert.deepEqual(rowHits(rows, source, 'north', say).map((h) => h.label), ['North'], 'only the name is matched');
  assert.equal(rowHits(rows, { ...source, details: undefined }, '')[0].details, undefined);
});

test('a source names its details to the client, and only fields its query reads', () => {
  assert.deepEqual(navOf(['coordinator']).nav.search.sources[0].details, ['carer', 'state']);
  assert.ok(!('details' in navOf(['carer']).nav.search.sources[0]));
  const { errors } = bundleFor('northwind-care', (f: any) => (f.navigation.search.sources[1].details = ['carer', 'salary']));
  assert.deepEqual(errors, [{ code: 'ui.ref.unknown_field', params: { node: 'nav.search.all_visits', field: 'salary' } }]);
});

test('every search catalogue case shows what it says', () => {
  const doc = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/shell/search.examples.yaml'), 'utf8'));
  assert.ok(doc.cases.length >= 4);
  for (const c of doc.cases) {
    const got: Record<string, string[]> = {};
    const pages = navHits(c.items, c.text).map((h) => h.label);
    if (pages.length) got.pages = pages;
    for (const s of c.sources) {
      const hits = rowHits(s.rows, s, c.text).map((h) => h.label);
      if (hits.length) got[s.id] = hits;
    }
    assert.deepEqual(got, c.shown, c.id);
  }
});

test('a native client gets no search (its plain fallback): the document names no source', () => {
  const { bundle } = bundleFor('northwind-care');
  for (const client of core.clients.filter((c) => c.platform !== 'web')) {
    const doc: any = compileScreen(bundle, { roles: ['carer', 'coordinator'], size: 'compact', client, locale: 'en', route: 'page.me' }).doc;
    assert.equal(doc.nav?.search, undefined, client.id);
    assert.ok(!JSON.stringify(doc).includes("q.occurrences.range"), client.id);
  }
});
