// The pack theme (ADR 012 point 5): layering, validation, and a renderer that reads only declared tokens.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, loadTenant, validateTheme } from '@s4/compiler';
import { resolveScheme } from '@s4/runtime/host';
import { ThemeOverlay } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const WEB = new URL('../../web/src/', import.meta.url).pathname;
const pack = loadTenant('oakridge-tutoring').packTheme;
const theme = (scheme: string, overlay: any = { set: {} }, p: any = pack) => compileTheme(core.tokens, core.resolver, overlay, scheme, 'comfortable', p);

test('the tutoring pack declares a theme and the tenants on that pack read it', () => {
  assert.ok(pack, 'packs/tutoring/ui/theme.yaml is loaded for a tenant with pack: tutoring');
  assert.equal(theme('light')['color.brand.primary'], pack.set['ref.color.primary.600']);
  assert.equal(theme('light', { set: {} }, null)['color.brand.primary'], '#2457d6', 'without a pack, the core value');
  for (const t of ['oakridge-tutoring', 'lumen-learning']) assert.deepEqual(bundleFor(t).errors, [], `${t} validates`);
});

test('layers: core scheme mapping, then the pack\'s own scheme values, then the agency; the palette is the pack\'s', () => {
  // the core dark mapping follows the pack's reference palette (warm surfaces), the pack's dark values win over it
  assert.equal(theme('dark')['color.surface.base'], pack.set['ref.color.neutral.950']);
  assert.equal(theme('dark')['color.brand.primary'], pack.set['ref.color.primary.400']);
  assert.equal(theme('light')['color.brand.primary'], pack.set['ref.color.primary.600']);
  assert.equal(theme('high-contrast')['color.text.muted'], '#000000', 'the core high-contrast layer');
  assert.equal(theme('high-contrast')['color.brand.primary'], pack.set['ref.color.primary.600'], 'pack palette under high-contrast');
  assert.equal(theme('dark', { set: { 'color.brand.primary': '#123456' } })['color.brand.primary'], '#123456');
  assert.equal(theme('light')['color.link'], pack.set['ref.color.primary.700']);
  assert.equal(theme('light', { set: {} }, { set: {} })['color.link'], '#2457d6', 'link follows the core palette by reference');
  assert.equal(Object.keys(theme('light')).some((k) => k.startsWith('ref.')), false, 'the reference tier is not in a compiled theme');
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

// Per-scheme values in the agency's overlay (lane KT): `schemes.<scheme>` sets a token for that scheme only, over the
// overlay's `set` and over the pack's own scheme values; the validator refuses an unknown scheme or token name.
const codesOf = (overlay: any, p: any = pack) => validateTheme(core.tokens, core.resolver, overlay, p).map((e) => `${e.code}:${e.params.scheme ?? ''}:${e.params.pair ?? e.params.token ?? e.params.px ?? ''}:${e.params.source ?? ''}`);

test('a tenant overlay sets a token per scheme: its scheme value wins in that scheme only', () => {
  const overlay = { set: { 'color.brand.primary': '#0f766e' }, schemes: { dark: { 'color.brand.primary': '#5fd4de' } } };
  assert.equal(theme('light', overlay)['color.brand.primary'], '#0f766e');
  assert.equal(theme('dark', overlay)['color.brand.primary'], '#5fd4de', 'the tenant dark value wins over set and over the pack dark value');
  assert.equal(theme('high-contrast', overlay)['color.brand.primary'], '#0f766e', 'a scheme it does not list keeps set');
  // a per-scheme alias resolves in that scheme's palette, and component tokens following it move with it
  const field = { set: {}, schemes: { dark: { 'color.surface.base': '{ref.color.neutral.800}' } } };
  assert.equal(theme('dark', field, null)['color.surface.base'], '#161b26');
  assert.equal(theme('light', field, null)['color.surface.base'], '#ffffff');
});

test('the validator refuses an unknown scheme or token name in a tenant overlay\'s scheme values', () => {
  assert.ok(codesOf({ set: {}, schemes: { sepia: {} } }).includes('ui.theme.unknown_scheme:sepia::tenant'));
  assert.ok(codesOf({ set: {}, schemes: { auto: {} } }).includes('ui.theme.unknown_scheme:auto::tenant'), 'auto is a default, not a scheme');
  assert.ok(codesOf({ set: {}, schemes: { dark: { 'colour.text': '#ffffff' } } }).includes('ui.theme.unknown_token::colour.text:tenant:dark'));
  assert.deepEqual(codesOf({ set: {}, schemes: { dark: { 'color.link': '{ref.color.primary.200}' } } }), []);
  // the schema refuses it too, and so does the whole tenant build
  assert.equal(ThemeOverlay.safeParse({ format: 'ui/1', set: {}, schemes: { sepia: {} }, defaults: { scheme: 'light', density: 'comfortable' } }).success, false);
  const { errors } = bundleFor('northwind-care', (f) => (f.theme.schemes = { sepia: { 'color.link': '#000000' } }));
  assert.ok(errors.some((e) => e.code === 'ui.theme.unknown_scheme' && e.params.scheme === 'sepia'), JSON.stringify(errors));
});

test('a per-scheme value is contrast-checked in its own scheme', () => {
  // a link colour readable on light surfaces fails on dark ones; a dark value of its own fixes it
  assert.ok(codesOf({ set: { 'color.link': '#1d48b0' } }, null).some((c) => c.startsWith('ui.theme.contrast_low:dark:color.link/')));
  assert.deepEqual(codesOf({ set: { 'color.link': '#1d48b0' }, schemes: { dark: { 'color.link': '#8fb0ff' }, 'high-contrast': {} } }, null), []);
  // and a dark value that breaks only dark is refused for dark only
  const low = codesOf({ set: {}, schemes: { dark: { 'color.text.default': '#333741' } } }, null).filter((c) => c.startsWith('ui.theme.contrast_low:'));
  assert.ok(low.length > 0 && low.every((c) => c.startsWith('ui.theme.contrast_low:dark:')), low.join(' '));
});

test('per-scheme font floor: a scheme value never lowers the body size below the touch minimum', () => {
  assert.ok(codesOf({ set: {}, schemes: { 'high-contrast': { 'font.size.body': '14px' } } }, null).includes('ui.theme.font_too_small:high-contrast:14:'));
  assert.deepEqual(codesOf({ set: {}, schemes: { 'high-contrast': { 'font.size.body': '18px' } } }, null), []);
});
