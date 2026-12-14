// Size-class theme values (lane KG-PPL, G-THEME-28): a theme (the agency's overlay or the pack's) may set tokens for
// one size class (`sizes: { compact: {...} }`), applied after that owner's scheme values and validated like them:
// an unknown size or token is refused and the contrast pairs hold per scheme on the sized values. A size with
// values has its own theme file, listed in the screen doc; a theme without `sizes` is compiled as before.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileScreen, compileTheme, loadTenant, sizesOf, validateTheme } from '@s4/compiler';
import { PackTheme, ThemeOverlay } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const pack = loadTenant('oakridge-tutoring').packTheme;
const at = (scheme: string, overlay: any, size?: string, p: any = pack) => compileTheme(core.tokens, core.resolver, overlay, scheme, 'comfortable', p, size);
const codes = (overlay: any, p: any = pack) => validateTheme(core.tokens, core.resolver, overlay, p).map((e) => `${e.code}:${e.params.size ?? ''}:${e.params.token ?? e.params.pair ?? ''}:${e.params.source ?? ''}`);

test('a size value applies at that size only, after the scheme values; other sizes and no size keep the base', () => {
  const overlay = {
    set: { 'color.surface.base': '#ffffff' },
    schemes: { light: { 'color.surface.base': '#f5f5f5' } },
    sizes: { compact: { 'color.surface.base': '#eeeeee', 'radius.card': '16px' } },
  };
  assert.equal(at('light', overlay)['color.surface.base'], '#f5f5f5', 'no size: the scheme value');
  assert.equal(at('light', overlay, 'medium')['color.surface.base'], '#f5f5f5', 'a size without values: the base');
  assert.equal(at('light', overlay, 'compact')['color.surface.base'], '#eeeeee', 'compact: the size value wins over the scheme value');
  assert.equal(at('light', overlay, 'compact')['radius.card'], '16px');
  assert.equal(at('light', overlay)['radius.card'], at('light', { set: {} })['radius.card'], 'no size: the base radius');
  assert.equal(at('light', overlay, 'compact')['mode.size'], 'compact');
  assert.equal(at('light', overlay)['mode.size'], undefined);
  // a theme with no sizes compiles the same with or without a size
  assert.deepEqual(at('dark', { set: {} }, 'compact'), { ...at('dark', { set: {} }), 'mode.size': 'compact' });
});

test('order: the pack\'s size values sit under the agency\'s set; the agency\'s size values win over its own scheme', () => {
  const p = { ...pack, sizes: { compact: { 'radius.card': '20px', 'space.5': '24px' } } };
  assert.equal(at('light', { set: {} }, 'compact', p)['radius.card'], '20px', 'the pack sets a size value');
  assert.equal(at('light', { set: { 'radius.card': '2px' } }, 'compact', p)['radius.card'], '2px', 'the agency\'s plain value wins over the pack\'s size value');
  assert.equal(at('light', { set: {}, sizes: { compact: { 'radius.card': '6px' } } }, 'compact', p)['radius.card'], '6px', 'the agency\'s size value wins over the pack\'s');
  assert.equal(at('light', { set: {} }, 'compact', p)['space.5'], '24px');
});

test('the validator refuses an unknown size or token in size values, in the pack and the agency\'s overlay', () => {
  assert.ok(codes({ set: {} }, { ...pack, sizes: { watch: {} } }).includes('ui.theme.unknown_size:::pack') === false);
  assert.ok(codes({ set: {} }, { ...pack, sizes: { watch: {} } }).some((c) => c.startsWith('ui.theme.unknown_size:')), 'a pack size that is no size class');
  assert.ok(codes({ set: {}, sizes: { compact: { 'colour.text': '#fff' } } }).includes('ui.theme.unknown_token::colour.text:tenant:compact'));
  assert.ok(codes({ set: {} }, { ...pack, sizes: { medium: { 'colour.text': '#fff' } } }).includes('ui.theme.unknown_token::colour.text:pack:medium'));
  assert.deepEqual(codes({ set: {}, sizes: { compact: { 'radius.card': '16px' } } }), []);
  // the schemas refuse an unknown size too
  const defaults = { scheme: 'light', density: 'comfortable' };
  assert.equal(ThemeOverlay.safeParse({ format: 'ui/1', set: {}, sizes: { watch: {} }, defaults }).success, false);
  assert.equal(PackTheme.safeParse({ format: 'theme/1', set: {}, sizes: { watch: {} } }).success, false);
  assert.equal(PackTheme.safeParse({ format: 'theme/1', set: {} }).success && PackTheme.parse({ format: 'theme/1', set: {} }).sizes !== undefined, true, 'a pack without sizes parses to none');
});

test('contrast is checked per scheme on the sized values: a low-contrast size is refused, other sizes are not', () => {
  // white text on the light surface: a pair that passes at the base and fails at compact only
  const bad = { set: {}, sizes: { compact: { 'color.text.default': '#ffffff' } } };
  const refused = validateTheme(core.tokens, core.resolver, bad, pack).filter((e) => e.code === 'ui.theme.contrast_low');
  assert.ok(refused.length > 0, 'refused');
  assert.ok(refused.every((e) => e.params.size === 'compact'), 'every refusal names the compact size');
  assert.ok(refused.some((e) => e.params.scheme === 'light'), 'in the light scheme');
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set: {} }, pack), [], 'the base theme has none');
  // a body size below the floor in a size value is refused
  const small = validateTheme(core.tokens, core.resolver, { set: {}, sizes: { compact: { 'font.size.body': '12px' } } }, pack);
  assert.ok(small.some((e) => e.code === 'ui.theme.font_too_small' && e.params.size === 'compact'), JSON.stringify(small));
});

test('sizesOf lists the sizes with values in size order; the screen doc names them and reads none for a plain theme', () => {
  assert.deepEqual(sizesOf({ set: {}, sizes: { large: {}, compact: {} } }, { sizes: { medium: {} } }), ['compact', 'medium', 'large']);
  assert.deepEqual(sizesOf({ set: {} }, pack), []);
  const doc = (mutate?: (f: any) => void, size = 'compact') => {
    const { bundle, errors } = bundleFor('oakridge-tutoring', mutate);
    assert.deepEqual(errors, []);
    const client = core.clients.find((c) => c.id === 'web-1')!;
    return compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: 'page.learners' }).doc as any;
  };
  assert.equal(doc().theme.sizes, undefined, 'a theme without sizes: no list');
  assert.deepEqual(doc((f) => (f.theme.sizes = { compact: { 'radius.card': '16px' } })).theme.sizes, ['compact']);
});

test('the host reads the size\'s theme file at a size the screen doc lists', () => {
  const host = readFileSync(join(import.meta.dirname, '..', '..', 'runtime', 'src', 'host.tsx'), 'utf8');
  assert.ok(host.includes("doc.theme.sizes?.includes(sizeClass) ? `-${sizeClass}` : ''"), 'themeRef appends -<size> only for a listed size');
});
