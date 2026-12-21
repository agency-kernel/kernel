// A region's section title (G-PCL-10): `title: { icon, count }` draws the region's label as a section title with a
// registry icon and a query's total, from the section-title tokens (by default a plain heading). The count is left
// out for a reader who may not run its query; the title stays.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, compileTheme, listTenants, loadTenant } from '@s4/compiler';
import { Page } from '@s4/schema';
import { sectionCount } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const withRegion = (title: unknown) => (f: any) => {
  const root = f.pages['page.learners'].layout;
  const grid = root.children.shift();
  root.children.unshift({ type: 'region', id: 'kpi_section', label: 'Key figures', title, children: [grid] });
};
const regionOf = (doc: any) => doc.root.children.find((n: any) => n.id === 'kpi_section');

test('G-PCL-10: a region title takes an optional icon and a query; nothing else', () => {
  const page = (title: unknown) => Page.safeParse({ format: 'ui/1', id: 'page.x', route: '/x', title: 'X', layout: { type: 'region', id: 'r', label: 'R', title, children: [] } }).success;
  assert.ok(page({}));
  assert.ok(page({ icon: 'users', count: { query: 'q.learners.list' } }));
  assert.ok(!page({ icon: 'users', tone: 'brand' }), 'an unknown key is refused');
  assert.ok(!page({ count: { query: 'learners' } }), 'the count is a query reference');
  assert.ok(!page({ count: 'q.learners.list' }), 'the count names its query');
});

test('G-PCL-10: the compiled region carries its title; the count only for a reader who may run its query', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('oakridge-tutoring', withRegion({ icon: 'users', count: { query: 'q.sessions.list' } }));
  assert.deepEqual(errors, []);
  const of = (roles: string[]) => regionOf(compileScreen(bundle, { roles, size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc);
  assert.deepEqual(of(['coordinator']).title, { icon: 'users', count: { query: 'q.sessions.list' } });
  assert.deepEqual(of(['manager']).title, { icon: 'users' }, 'the manager may not read sessions: no count, the title stays');
  const plain = bundleFor('oakridge-tutoring', withRegion(undefined));
  assert.equal(regionOf(compileScreen(plain.bundle, { roles: ['manager'], size: 'expanded', client: web, locale: 'en', route: 'page.learners' }).doc).title, undefined, 'no title: none sent');
});

test('G-PCL-10: section-title tokens default to a plain heading in every tenant and scheme', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      assert.equal(t['section.title.text'], t['color.text.heading'], `${name} ${scheme}`);
      for (const k of ['background', 'stripe', 'icon.background']) assert.equal(t[`section.title.${k}`], t['color.surface.clear'], `${name} ${scheme} ${k}`);
      assert.equal(t['section.title.transform'], t['font.label.transform']);
    }
  }
});

test('G-PCL-10: sectionCount reads a list total or a count query; nothing on error or while unknown', () => {
  assert.equal(sectionCount({ rows: [], total: 12 }), 12);
  assert.equal(sectionCount({ rows: [{ count: 4 }] }), 4);
  assert.equal(sectionCount({ rows: [], total: 3, error: { code: 'x' } }), undefined);
  assert.equal(sectionCount({ rows: [] }), undefined);
  assert.equal(sectionCount(null), undefined);
});

test('G-PCL-10: a count naming an unknown query is refused at build', () => {
  const { errors } = bundleFor('oakridge-tutoring', withRegion({ count: { query: 'q.nope.list' } }));
  assert.deepEqual(errors.map((e) => `${e.code}:${e.params.query}`), ['ui.ref.unknown_query:q.nope.list']);
});
