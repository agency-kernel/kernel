// Navigation tokens (G-THEME-25): a menu item's padding, radius and label weight (and the current item's weight), and
// the side panel's shadow. Each defaults to what the navigation rules read before them (no shadow), so a tenant that
// sets none renders as before; a tenant or pack sets any of them by value, on the web and on native.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { navItemShape, sidebarShadow } from '../../native/src/nav-shape.ts';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);

// token -> what the navigation rules read before it (a token name, or a literal CSS value)
const WAS: Record<string, string> = {
  'nav.item.paddingX': '10px',
  'nav.item.paddingY': '6px',
  'nav.item.radius': 'radius.card',
  'nav.item.weight': 'font.weight.regular',
  'nav.item.current.weight': 'font.weight.strong',
  'nav.sidebar.shadow': '0 0 0 transparent',
};

test('navigation tokens default to what the navigation rules read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(WAS)) {
          const want = was in t ? t[was] : was;
          if (t[tok] !== want) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${want}`);
        }
      }
  }
  assert.deepEqual(diff, []);
});

test('a tenant overlay restyles menu items and the side panel through the navigation tokens; unknown names are refused', () => {
  const set = {
    'nav.item.paddingX': '{space.4}',
    'nav.item.paddingY': '{space.2}',
    'nav.item.radius': '{radius.pill}',
    'nav.item.weight': '{font.weight.medium}',
    'nav.item.current.weight': '{font.weight.bold}',
    'nav.sidebar.shadow': '{shadow.raised}',
  };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(Object.keys(set).map((k) => t[k]), ['16px', '8px', '999px', '500', '700', t['shadow.raised']]);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }, undefined), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'nav.rail.shadow': '{shadow.raised}' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:nav.rail.shadow'), codes.join(' '));
});

test('web menu items and the side panel read the navigation tokens', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const decls = (sel: string) =>
    (new RegExp(`^${sel.replace(/[.[\]']/g, (c) => `\\${c}`)} \\{([^}]*)\\}`, 'm').exec(css)?.[1] ?? '')
      .split(';')
      .map((d) => d.trim());
  for (const d of ['padding: var(--nav-item-paddingY) var(--nav-item-paddingX)', 'border-radius: var(--nav-item-radius)', 'font-weight: var(--nav-item-weight)']) assert.ok(decls('.nav-link').includes(d), `.nav-link has ${d}`);
  assert.ok(decls(".nav-link[aria-current='page']").includes('font-weight: var(--nav-item-current-weight)'), 'the current item reads its weight');
  for (const sel of ['.nav-sidebar', '.nav-rail']) assert.ok(decls(sel).includes('box-shadow: var(--nav-sidebar-shadow)'), `${sel} reads the side panel shadow`);
  for (const sel of ['.nav-rail .nav-link', '.nav-bottom-tabs .nav-link']) assert.ok(decls(sel).includes('padding: var(--nav-item-paddingY) 2px'), `${sel} reads the vertical padding`);
});

test('native menu items and the side panel read the navigation tokens; a shadow that draws nothing is left out', () => {
  const base = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  assert.deepEqual(navItemShape(base, false, false), { box: { paddingVertical: 6, paddingHorizontal: 10, borderRadius: 8 }, label: { fontWeight: '400' } });
  assert.deepEqual(navItemShape(base, true, true), { box: { paddingVertical: 6, paddingHorizontal: 2, borderRadius: 8 }, label: { fontWeight: '600' } });
  assert.deepEqual(sidebarShadow(base), {});
  const t = compileTheme(core.tokens, core.resolver, { set: { 'nav.item.paddingX': '{space.4}', 'nav.item.radius': '{radius.pill}', 'nav.item.current.weight': '{font.weight.bold}', 'nav.sidebar.shadow': '{shadow.raised}' } }, 'light', 'comfortable');
  assert.deepEqual(navItemShape(t, true, false), { box: { paddingVertical: 6, paddingHorizontal: 16, borderRadius: 999 }, label: { fontWeight: '700' } });
  assert.deepEqual(sidebarShadow(t), { boxShadow: t['shadow.raised'], zIndex: 1 });
  const app = readFileSync(join(SPIKE, 'native', 'src', 'NativeApp.tsx'), 'utf8');
  assert.match(app, /navItemShape\(theme, selected, vertical\)/);
  assert.match(app, /\.\.\.sidebarShadow\(theme\)/);
});
