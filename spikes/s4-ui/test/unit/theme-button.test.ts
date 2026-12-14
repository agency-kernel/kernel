// Button shape tokens (G-THEME-23): the radius and label weight of each button kind, the shared horizontal padding,
// and the primary button's shadow. Each defaults to what the button rules read before them (no shadow), so a tenant
// that sets none renders as before; a tenant or pack sets any of them by value, on the web and on native.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { buttonShape } from '../../native/src/button-shape.ts';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);

// token -> what the button rules read before it existed (a token name, or a literal CSS value)
const WAS: Record<string, string> = {
  'button.radius': 'radius.card',
  'button.paddingX': '14px',
  'button.weight': 'font.weight.regular',
  'button.primary.radius': 'radius.card',
  'button.primary.weight': 'font.weight.strong',
  'button.primary.shadow': 'transparent',
  'button.secondary.radius': 'radius.card',
  'button.secondary.weight': 'font.weight.regular',
};

test('button tokens default to what the button rules read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(WAS)) {
          const want = was in t ? t[was] : was;
          // a shadow that draws nothing: every part zero, its colour clear
          const got = tok.endsWith('.shadow') ? (/^0 0 0 transparent$/.test(t[tok]) ? 'transparent' : t[tok]) : t[tok];
          if (got !== want) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${want}`);
        }
      }
  }
  assert.deepEqual(diff, []);
});

test('a tenant overlay restyles each button kind through the button tokens; unknown names are refused', () => {
  const set = {
    'button.radius': '{radius.sm}',
    'button.paddingX': '{space.5}',
    'button.weight': '{font.weight.medium}',
    'button.primary.radius': '{radius.pill}',
    'button.primary.weight': '{font.weight.bold}',
    'button.primary.shadow': '{shadow.raised}',
    'button.secondary.radius': '{radius.lg}',
    'button.secondary.weight': '{font.weight.strong}',
  };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(
    Object.keys(set).map((k) => t[k]),
    ['4px', '20px', '500', '999px', '700', t['shadow.raised'], '12px', '600'],
  );
  assert.notEqual(t['button.primary.shadow'], 'none');
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }, undefined), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'button.danger.radius': '4px' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:button.danger.radius'), codes.join(' '));
});

test('web buttons read the button tokens', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const decls = (sel: string) =>
    (new RegExp(`^${sel.replace(/\./g, '\\.')} \\{([^}]*)\\}`, 'm').exec(css)?.[1] ?? '')
      .split(';')
      .map((d) => d.trim());
  for (const d of ['padding: 0 var(--button-paddingX)', 'border-radius: var(--button-radius)', 'font-weight: var(--button-weight)']) assert.ok(decls('.btn').includes(d), `.btn has ${d}`);
  for (const d of ['font-weight: var(--button-primary-weight)', 'border-radius: var(--button-primary-radius)', 'box-shadow: var(--button-primary-shadow)'])
    assert.ok(decls('.btn.primary').includes(d), `.btn.primary has ${d}`);
  for (const d of ['font-weight: var(--button-secondary-weight)', 'border-radius: var(--button-secondary-radius)']) assert.ok(decls('.btn.secondary').includes(d), `.btn.secondary has ${d}`);
});

test('native buttons read the button tokens; a shadow that draws nothing is left out', () => {
  const base = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  assert.deepEqual(buttonShape(base, 'default'), { box: { borderRadius: 8, paddingHorizontal: 14 }, label: { fontWeight: '400' } });
  assert.deepEqual(buttonShape(base, 'primary'), { box: { borderRadius: 8, paddingHorizontal: 14 }, label: { fontWeight: '600' } });
  const t = compileTheme(core.tokens, core.resolver, { set: { 'button.primary.radius': '{radius.pill}', 'button.primary.shadow': '{shadow.raised}', 'button.paddingX': '20px', 'button.radius': '2px' } }, 'light', 'comfortable');
  assert.deepEqual(buttonShape(t, 'primary').box, { borderRadius: 999, paddingHorizontal: 20, boxShadow: t['shadow.raised'] });
  assert.deepEqual(buttonShape(t, 'default').box, { borderRadius: 2, paddingHorizontal: 20 });
  // the shell header's quick actions are primary buttons too
  assert.match(readFileSync(join(SPIKE, 'native', 'src', 'NativeApp.tsx'), 'utf8'), /\.\.\.buttonShape\(theme, 'primary'\)\.box/);
});
