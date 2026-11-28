// The pack theme (ADR 012 point 5): layering, validation, and a renderer that reads only declared tokens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, loadTenant, validateTheme } from '@s4/compiler';
import { resolveScheme } from '@s4/runtime/host';
import { bundleFor, core } from './helpers.ts';

const WEB = new URL('../../web/src/', import.meta.url).pathname;
const pack = loadTenant('oakridge-tutoring').packTheme;
const theme = (scheme: string, overlay: any = { set: {} }, p: any = pack) => compileTheme(core.tokens, core.resolver, overlay, scheme, 'comfortable', p);

test('the tutoring pack declares a theme and the tenants on that pack read it', () => {
  assert.ok(pack, 'packs/tutoring/ui/theme.yaml is loaded for a tenant with pack: tutoring');
  assert.equal(theme('light')['color.brand.primary'], pack.set['color.brand.primary']);
  assert.equal(theme('light', { set: {} }, null)['color.brand.primary'], '#2457d6', 'without a pack, the core value');
  for (const t of ['oakridge-tutoring', 'lumen-learning']) assert.deepEqual(bundleFor(t).errors, [], `${t} validates`);
});

test('layers: the pack scheme replaces the core scheme; an undeclared scheme keeps the core values; the agency wins', () => {
  assert.equal(theme('dark')['color.surface.base'], pack.schemes.dark['color.surface.base']);
  assert.notEqual(theme('dark')['color.surface.base'], core.resolver.modifiers.scheme.dark['color.surface.base']);
  assert.equal(theme('high-contrast')['color.text.muted'], core.resolver.modifiers.scheme['high-contrast']['color.text.muted']);
  assert.equal(theme('high-contrast')['color.brand.primary'], pack.set['color.brand.primary'], 'pack base under high-contrast');
  assert.equal(theme('dark', { set: { 'color.brand.primary': '#123456' } })['color.brand.primary'], '#123456');
  assert.equal(theme('light')['color.link'], pack.set['color.link']);
  assert.equal(theme('light', { set: {} }, { set: {} })['color.link'], '#2457d6', 'link follows the primary by reference');
});

test('a pack may not add token names, name an unknown scheme, or break contrast', () => {
  const codes = (p: any) => validateTheme(core.tokens, core.resolver, { set: {} }, p).map((e) => `${e.code}:${e.params.pair ?? e.params.token ?? e.params.scheme}`);
  assert.deepEqual(codes(pack), []);
  assert.ok(codes({ set: { 'color.brand.sparkle': '#ffffff' } }).includes('ui.theme.unknown_token:color.brand.sparkle'));
  assert.ok(codes({ set: {}, schemes: { dark: { 'colour.text': '#fff' } } }).includes('ui.theme.unknown_token:colour.text'));
  assert.ok(codes({ set: {}, schemes: { sepia: {} } }).includes('ui.theme.unknown_scheme:sepia'));
  const dim = { set: pack.set, schemes: { dark: { ...pack.schemes.dark, 'color.text.muted': '#4a4038' } } };
  assert.ok(codes(dim).some((c) => c.startsWith('ui.theme.contrast_low:color.text.muted/')), 'muted text too dark in dark mode');
  const rgb = { set: { ...pack.set, 'color.link': 'rgb(1 2 3)' } };
  assert.ok(codes(rgb).some((c) => c.startsWith('ui.theme.contrast_low:color.link/')), 'a colour that cannot be measured is refused');
});

test('a tenant naming a missing pack is refused', () => {
  const { errors } = bundleFor('oakridge-tutoring', (f) => (f.pack = { id: 'nope', exists: false }));
  assert.ok(errors.some((e) => e.code === 'ui.pack.unknown' && e.params.pack === 'nope'));
});

test('auto scheme follows the device preference; a named scheme is taken as is', () => {
  assert.equal(resolveScheme('auto', true), 'dark');
  assert.equal(resolveScheme('auto', false), 'light');
  assert.equal(resolveScheme('high-contrast', true), 'high-contrast');
});

test('the web renderer reads only declared tokens: no raw colours, no fallbacks, no unknown variable', () => {
  const declared = new Set(Object.keys(theme('light')).map((k) => `--${k.replace(/\./g, '-')}`));
  const files = readdirSync(WEB).filter((f) => /\.(css|tsx)$/.test(f));
  const bad: string[] = [];
  for (const f of files) {
    const text = readFileSync(join(WEB, f), 'utf8');
    for (const m of text.matchAll(/var\((--[a-zA-Z0-9-]+)\s*(,)?/g)) {
      if (!declared.has(m[1])) bad.push(`${f}: unknown ${m[1]}`);
      if (m[2]) bad.push(`${f}: fallback on ${m[1]}`);
    }
    if (f.endsWith('.css')) {
      const body = text.replace(/\/\*[\s\S]*?\*\//g, '');
      for (const m of body.matchAll(/#[0-9a-fA-F]{3,8}\b|\b(rgb|rgba|hsl|hsla|oklch)\(/g)) bad.push(`${f}: raw colour ${m[0]}`);
    }
  }
  assert.deepEqual(bad, []);
});
