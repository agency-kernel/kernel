// The body size floor per input class (G-THEME-12): each size class is touch or pointer (resolver constraints.input:
// compact and medium touch, expanded and up pointer), and min_font_px gives each one's floor (touch 16, pointer 14).
// A size class's own values may go down to its input's floor; the base set and the scheme values reach every size
// class, so they keep the touch floor. Native is touch at every size class: its token build refuses a body under 16
// anywhere, and its renderer never draws body text under the touch floor.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { SIZE_CLASSES } from '@s4/schema';
import { compileTheme, inputOf, validateTheme } from '@s4/compiler';
import { core } from './helpers.ts';
import { html } from './native-render.ts';

const { ThemeCtx, Txt } = await import('../../native/src/registry.tsx');
const { buildNativeThemes, touchFloorProblems } = await import('../../native/src/theme/build.ts');
const { TokenError } = await import('../../native/src/theme/tokens.ts');

const small = (overlay: any) =>
  validateTheme(core.tokens, core.resolver, overlay)
    .filter((e) => e.code === 'ui.theme.font_too_small')
    .map((e) => [e.params.size ?? '-', e.params.scheme ?? '-', e.params.input, e.params.min, e.params.px].join(' '));

test('every size class has an input class: compact and medium touch, expanded and up pointer', () => {
  assert.deepEqual(Object.fromEntries(SIZE_CLASSES.map((s) => [s, inputOf(core.resolver, s)])), { compact: 'touch', medium: 'touch', expanded: 'pointer', large: 'pointer', xlarge: 'pointer' });
  assert.deepEqual(Object.keys(core.resolver.constraints.input).sort(), [...SIZE_CLASSES].sort(), 'the resolver names each size class once');
});

test('a pointer size class may set a 14px body, a touch one may not; the set and the schemes keep the touch floor', () => {
  assert.deepEqual(small({ set: {}, sizes: { expanded: { 'font.size.body': '14px' }, large: { 'font.size.body': '14px' }, xlarge: { 'font.size.body': '15px' } } }), []);
  assert.deepEqual(small({ set: {}, sizes: { expanded: { 'font.size.body': '13px' } } }), ['expanded - pointer 14 13']);
  assert.deepEqual(small({ set: {}, sizes: { compact: { 'font.size.body': '14px' }, medium: { 'font.size.body': '15px' } } }), ['compact - touch 16 14', 'medium - touch 16 15']);
  assert.deepEqual(small({ set: { 'font.size.body': '14px' } }), ['- - touch 16 14'], 'the set reaches every size class');
  assert.deepEqual(small({ set: {}, schemes: { dark: { 'font.size.body': '14px' } } }), ['- dark touch 16 14'], 'so does a scheme value');
  assert.deepEqual(small({ set: {}, sizes: { expanded: { schemes: { dark: { 'font.size.body': '14px' } } }, compact: { schemes: { dark: { 'font.size.body': '14px' } } } } }), ['compact dark touch 16 14'], "a size class's scheme values follow its input");
});

test('the compiled theme names both floors', () => {
  const t = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  assert.deepEqual([t['font.min.touch'], t['font.min.pointer']], ['16px', '14px']);
});

test('native: the token build refuses a body under the touch floor in any size class; its text never draws under it', () => {
  assert.doesNotThrow(() => buildNativeThemes(core.tokens, core.resolver));
  const overlay = { set: {}, sizes: { expanded: { 'font.size.body': '14px', schemes: { dark: { 'font.size.body': '15px' } } } } };
  assert.deepEqual(touchFloorProblems(core.resolver, overlay), [
    'font.size.body: 14px in size expanded is under the touch floor 16px (ui.theme.font_too_small, input touch)',
    'font.size.body: 15px in size expanded, scheme dark is under the touch floor 16px (ui.theme.font_too_small, input touch)',
  ]);
  assert.throws(() => buildNativeThemes(core.tokens, core.resolver, { overlay, strict: false }), (e: unknown) => e instanceof TokenError && /in size expanded is under the touch floor/.test(String(e)));
  const draw = (theme: Record<string, string>) => html(h(ThemeCtx.Provider, { value: theme }, h(Txt, null, 'Hello')));
  assert.match(draw({ 'font.size.body': '14px', 'font.min.touch': '16px' }), /font-size:16px/, 'a pointer size class value is drawn at the touch floor');
  assert.match(draw({ 'font.size.body': '18px', 'font.min.touch': '16px' }), /font-size:18px/, 'a larger body is kept');
});
