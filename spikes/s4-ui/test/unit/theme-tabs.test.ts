// Tab tokens (G-THEME-27): a tab's horizontal padding and label weight, the selected tab's weight and indicator
// width. Each defaults to what the tab rules read before them, so a tenant that sets none renders as before; a tenant
// or pack sets any of them by value. Native tabs read these and the existing tab colour tokens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { tabShape } from '../../native/src/tab-shape.ts';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);

// token -> what the tab rules read before it (a token name, or a literal CSS value)
const WAS: Record<string, string> = {
  'tab.paddingX': '16px',
  'tab.weight': 'font.weight.regular',
  'tab.active.weight': 'font.weight.strong',
  'tab.active.indicatorWidth': '3px',
};

test('tab tokens default to what the tab rules read before them, in every tenant, scheme and density', () => {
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

test('a tenant overlay restyles tabs through the tab tokens; unknown names are refused', () => {
  const set = { 'tab.paddingX': '{space.3}', 'tab.weight': '{font.weight.medium}', 'tab.active.weight': '{font.weight.bold}', 'tab.active.indicatorWidth': '{border.width.thick}', 'tab.radius': '{radius.pill}', 'tab.active.background': '{color.brand.soft}' };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(Object.keys(set).map((k) => t[k]), ['12px', '500', '700', '2px', '999px', t['color.brand.soft']]);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }, undefined), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'tab.active.indicatorHeight': '2px' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:tab.active.indicatorHeight'), codes.join(' '));
});

test('web tabs read the tab tokens', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const decls = (sel: string) =>
    (new RegExp(`^${sel.replace(/[.[\]']/g, (c) => `\\${c}`)} \\{([^}]*)\\}`, 'm').exec(css)?.[1] ?? '')
      .split(';')
      .map((d) => d.trim());
  for (const d of ['padding: 0 var(--tab-paddingX)', 'font-weight: var(--tab-weight)', 'border-bottom: var(--tab-active-indicatorWidth) solid transparent'])
    assert.ok(decls(".tablist [role='tab']").includes(d), `a tab has ${d}`);
  assert.ok(decls(".tablist [role='tab'][aria-selected='true']").includes('font-weight: var(--tab-active-weight)'), 'the selected tab reads its weight');
});

test('native tabs read the tab tokens', () => {
  const base = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  assert.deepEqual(tabShape(base, true), {
    strip: { borderColor: base['color.surface.border'] },
    box: { paddingHorizontal: 16, borderBottomWidth: 3, borderColor: base['color.brand.primary'] },
    label: { color: base['color.text.default'], fontWeight: '600' },
  });
  assert.deepEqual(tabShape(base, false).box.borderColor, 'transparent');
  assert.deepEqual(tabShape(base, false).label, { color: base['color.text.muted'], fontWeight: '400' });
  const t = compileTheme(core.tokens, core.resolver, { set: { 'tab.paddingX': '{space.3}', 'tab.active.indicatorWidth': '{border.width.thick}', 'tab.active.weight': '{font.weight.bold}', 'tab.active.indicator': '{color.brand.secondary}', 'tab.text': '{color.text.default}' } }, 'light', 'comfortable');
  assert.deepEqual(tabShape(t, true).box, { paddingHorizontal: 12, borderBottomWidth: 2, borderColor: t['color.brand.secondary'] });
  assert.equal(tabShape(t, true).label.fontWeight, '700');
  assert.equal(tabShape(t, false).label.color, t['color.text.default']);
  assert.match(readFileSync(join(SPIKE, 'native', 'src', 'registry.tsx'), 'utf8'), /\.\.\.tabShape\(th\.t, i === cur\)\.box/);
});
