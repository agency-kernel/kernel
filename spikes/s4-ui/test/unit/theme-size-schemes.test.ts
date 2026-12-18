// G-THEME-31: per-scheme values inside a size class. A theme (the agency's overlay or the pack's) may set, in one size
// class, values for one scheme only (`sizes: { compact: { schemes: { dark: {...} } } }`): a phone's dark ground that
// is not the desktop's. They apply after that size's own values, at that size and scheme only, and are validated like
// scheme values: an unknown scheme or token is refused, contrast is checked on them and the body size floor holds.
// Both renderers read the compiled `<scheme>-<density>-<size>.json`, which carries them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileTheme, loadTenant, sizesOf, validateTheme } from '@s4/compiler';
import { ThemeOverlay } from '@s4/schema';
import { core } from './helpers.ts';

const pack = loadTenant('oakridge-tutoring').packTheme;
const at = (scheme: string, overlay: any, size?: string, p: any = pack) => compileTheme(core.tokens, core.resolver, overlay, scheme, 'comfortable', p, size);
const errs = (overlay: any, p: any = pack) => validateTheme(core.tokens, core.resolver, overlay, p);

const PHONE = {
  set: {},
  schemes: { dark: { 'color.surface.base': '#101418' } },
  sizes: { compact: { 'color.surface.base': '#fcfcfd', schemes: { dark: { 'color.surface.base': '#000000' } } } },
};

test('G-THEME-31 a size value for one scheme applies at that size and scheme only, after the size value', () => {
  assert.equal(at('dark', PHONE, 'compact')['color.surface.base'], '#000000', 'SIZE SCHEME VALUE at compact dark');
  assert.equal(at('light', PHONE, 'compact')['color.surface.base'], '#fcfcfd', 'compact light: the size value');
  assert.equal(at('dark', PHONE)['color.surface.base'], '#101418', 'dark, no size: the scheme value');
  assert.equal(at('dark', PHONE, 'medium')['color.surface.base'], '#101418', 'dark at a size without values');
  assert.deepEqual(sizesOf(PHONE), ['compact'], 'the size still has its own theme file');
  // `schemes` is no token: it never reaches the compiled theme
  assert.equal(at('dark', PHONE, 'compact').schemes, undefined);
});

test('G-THEME-31 order: the pack\'s size scheme values sit under the agency\'s; the agency\'s win', () => {
  const p = { ...pack, sizes: { compact: { 'radius.card': '20px', schemes: { dark: { 'radius.card': '22px' } } } } };
  assert.equal(at('dark', { set: {} }, 'compact', p)['radius.card'], '22px', 'the pack\'s size scheme value');
  assert.equal(at('light', { set: {} }, 'compact', p)['radius.card'], '20px');
  assert.equal(at('dark', { set: { 'radius.card': '2px' } }, 'compact', p)['radius.card'], '2px', 'the agency\'s plain value wins over the pack\'s');
  const own = { set: {}, sizes: { compact: { schemes: { dark: { 'radius.card': '6px' } } } } };
  assert.equal(at('dark', own, 'compact', p)['radius.card'], '6px', 'the agency\'s size scheme value wins');
});

test('G-THEME-31 the validator refuses an unknown scheme or token in a size\'s scheme values, and checks contrast and the floor', () => {
  assert.deepEqual(errs(PHONE), [], 'a valid phone theme passes');
  assert.equal(ThemeOverlay.safeParse({ format: 'ui/1', ...PHONE, defaults: { scheme: 'auto', density: 'comfortable' } }).success, true, 'the schema takes it');
  const codes = (o: any, p: any = pack) => errs(o, p).map((e) => `${e.code}:${e.params.scheme ?? ''}:${e.params.token ?? ''}:${e.params.source ?? ''}`);
  assert.ok(codes({ set: {}, sizes: { compact: { schemes: { dusk: {} } } } }).includes('ui.theme.unknown_scheme:dusk::tenant:compact'), 'UNKNOWN SIZE SCHEME refused');
  assert.ok(codes({ set: {}, sizes: { compact: { schemes: { dark: { 'colour.ground': '#000' } } } } }).includes('ui.theme.unknown_token::colour.ground:tenant:compact:dark'), 'UNKNOWN SIZE SCHEME TOKEN refused');
  assert.ok(codes({ set: {} }, { ...pack, sizes: { compact: { schemes: { dusk: {} } } } }).some((c) => c.startsWith('ui.theme.unknown_scheme:dusk')));
  // white text on a white dark-phone ground: refused at compact in dark only
  const low = errs({ set: {}, sizes: { compact: { schemes: { dark: { 'color.surface.base': '#ffffff', 'color.surface.raised': '#ffffff' } } } } }).filter((e) => e.code === 'ui.theme.contrast_low');
  assert.ok(low.length > 0 && low.every((e) => e.params.size === 'compact' && e.params.scheme === 'dark'), `SIZE SCHEME CONTRAST checked: ${JSON.stringify(low)}`);
  const small = errs({ set: {}, sizes: { compact: { schemes: { dark: { 'font.size.body': '12px' } } } } });
  assert.ok(small.some((e) => e.code === 'ui.theme.font_too_small' && e.params.size === 'compact' && e.params.scheme === 'dark'), `SIZE SCHEME FLOOR held: ${JSON.stringify(small)}`);
});
