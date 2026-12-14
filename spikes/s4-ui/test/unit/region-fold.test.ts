// G27: a foldable region. `collapsible: { label, collapsed }` folds the region's children behind a disclosure button;
// the compiled page carries the translated label and the start state, a drawer region drops it, and the queries of a
// region folded at first leave the page's budget for the lazy one (they run when the user opens it).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadTenant, pageQueries } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const PAGE = 'page.sessions';

/** The sessions page with its `list` table moved into a region that folds behind "More". */
const foldList = (f: any, fold: Record<string, unknown>, extra: Record<string, unknown> = {}) => {
  const layout = f.pages[PAGE].layout;
  const i = layout.children.findIndex((n: any) => n.id === 'list');
  layout.children[i] = { type: 'region', id: 'more', label: 'Sessions', collapsible: fold, ...extra, children: [layout.children[i]] };
  return f;
};
const regionOf = (doc: any) => doc.root.children.find((n: any) => n.id === 'more');
const compiled = (mutate: (f: any) => void) => {
  const b = bundleFor(TENANT, mutate);
  assert.deepEqual(b.errors, [], 'the page validates');
  return compileScreen(b.bundle, { roles: ['coordinator'], size: 'expanded', client: web, locale: 'en', route: PAGE }).doc as any;
};

test('G27: a collapsible region compiles with its translated label and start state', () => {
  assert.deepEqual(regionOf(compiled((f) => foldList(f, { label: { t: 'runtime.more' }, collapsed: true }))).collapsible, { label: 'More', collapsed: true });
  assert.deepEqual(regionOf(compiled((f) => foldList(f, { label: 'See more' }))).collapsible, { label: 'See more', collapsed: false });
  // a region without it compiles as before
  const plain = compileScreen(bundleFor(TENANT).bundle, { roles: ['coordinator'], size: 'expanded', client: web, locale: 'en', route: PAGE }).doc as any;
  assert.ok(!JSON.stringify(plain).includes('"collapsible"'));
});

test('G27: a drawer region ignores collapsible', () => {
  const doc = compiled((f) => foldList(f, { label: 'See more', collapsed: true }, { drawer: { open_on: 'more', close: { route: PAGE } } }));
  const r = regionOf(doc);
  assert.ok(r.drawer, 'still a drawer');
  assert.equal(r.collapsible, undefined);
});

test('G27: collapsible takes only label and collapsed', () => {
  const b = bundleFor(TENANT, (f) => foldList(f, { label: 'See more', open: true }));
  assert.ok(b.errors.length > 0, 'an unknown key is refused');
  const c = bundleFor(TENANT, (f) => foldList(f, { collapsed: true }));
  assert.ok(c.errors.length > 0, 'the label is required');
});

test('G27: the queries of a region folded at first are lazy, a shown one loads with the page', () => {
  const before = pageQueries(structuredClone(loadTenant(TENANT)).pages[PAGE]);
  const folded = pageQueries(foldList(structuredClone(loadTenant(TENANT)), { label: 'More', collapsed: true }).pages[PAGE]);
  assert.deepEqual(folded, { page: before.page - 1, lazy: before.lazy + 1 }, 'the folded table query runs on opening');
  const shown = pageQueries(foldList(structuredClone(loadTenant(TENANT)), { label: 'More' }).pages[PAGE]);
  assert.deepEqual(shown, before, 'a region shown at first loads its table with the page');
});
