// Menu group look (G-PCL-8): a group label takes its case from `nav.group.transform` (uppercase, as before), a group
// may carry an `icon` drawn before its label, and `nav.group.expanded.{background,text,border}` style the open group (by
// default the closed values), on the web and on native.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileScreen, compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { Navigation } from '@s4/schema';
import { groupLook } from '../../native/src/nav-shape.ts';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);

test('G-PCL-8: group tokens default to today\'s look in every tenant and scheme', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      if (t['nav.group.transform'] !== 'uppercase') diff.push(`${name} ${scheme} transform=${t['nav.group.transform']}`);
      for (const k of ['background', 'text', 'border']) if (t[`nav.group.expanded.${k}`] !== t[`nav.group.${k}`]) diff.push(`${name} ${scheme} open.${k}`);
    }
  }
  assert.deepEqual(diff, []);
});

test('G-PCL-8: an overlay sets the group case and open look; an unknown case is refused', () => {
  const set = { 'nav.group.transform': 'none', 'nav.group.expanded.background': '{color.brand.primary}', 'nav.group.expanded.text': '{color.brand.onPrimary}' };
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }), []);
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.equal(t['nav.group.transform'], 'none');
  assert.equal(t['nav.group.expanded.background'], t['color.brand.primary']);
  assert.equal(t['nav.group.expanded.border'], t['nav.group.border'], 'an open value not set stays the closed one');
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'nav.group.transform': 'small-caps' } }).map((e) => `${e.code}:${e.params.token}=${e.params.value}`);
  assert.deepEqual(codes, ['ui.theme.unknown_choice:nav.group.transform=small-caps']);
});

test('G-PCL-8: a group takes an optional registry icon, and the compiled navigation sends it', () => {
  const nav = (g: unknown) => Navigation.safeParse({ format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'a', label: 'A', icon: 'calendar', route: 'page.a', group: 'g' }], groups: g });
  assert.ok(nav([{ id: 'g', label: 'G', icon: 'calendar' }]).success);
  assert.ok(!nav([{ id: 'g', label: 'G', icon: 7 }]).success, 'an icon is a name');
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('brightpath', (f: any) => {
    f.navigation.groups[1].icon = 'receipt';
  });
  assert.deepEqual(errors, []);
  const groups = (compileScreen(bundle, { roles: ['planner', 'finance'], size: 'expanded', client: web, locale: 'en', route: 'page.planning' }).doc as any).nav.groups;
  assert.deepEqual(groups, [{ id: 'setup', label: 'Setup' }, { id: 'finance', label: 'Finance', icon: 'receipt', collapsed: true }]);
});

test('G-PCL-8: native groupLook reads the case and the open values, falling back to the closed ones', () => {
  const t = { 'nav.group.transform': 'none', 'nav.group.text': '#555', 'nav.group.background': 'transparent', 'nav.group.expanded.text': '#fff', 'nav.group.expanded.background': '#e60' };
  assert.deepEqual([groupLook(t, false).text, groupLook(t, false).background, groupLook(t, false).transform], ['#555', 'transparent', 'none']);
  assert.deepEqual([groupLook(t, true).text, groupLook(t, true).background], ['#fff', '#e60']);
  assert.equal(groupLook({}, true).transform, 'uppercase', 'no token: uppercase as before');
  assert.equal(groupLook({ 'nav.group.transform': 'bogus' }, false).transform, 'uppercase');
});

test('G-PCL-8: the web shell reads the group tokens and draws the group icon', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  assert.match(css, /\n\.nav-group-label \{[^}]*text-transform: var\(--nav-group-transform\)/);
  assert.match(css, /button\.nav-group-label\[aria-expanded='true'\] \{[^}]*background: var\(--nav-group-expanded-background\)/);
  assert.ok(readFileSync(join(SPIKE, 'web', 'src', 'main.tsx'), 'utf8').includes('{g.icon ? <Icon name={g.icon} /> : null}'));
});

test('G-PCL-8: native draws no group outline while the border is clear (no shift from today)', () => {
  assert.equal(groupLook({ 'nav.group.border': 'transparent' }, false).borderWidth, 0);
  assert.equal(groupLook({ 'nav.group.border': 'transparent', 'nav.group.expanded.border': '#e60' }, true).borderWidth, 1);
});
