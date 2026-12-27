// The parts ds-foundations gives tokens of their own (the page's sheet, the main button, how long a change takes) draw
// what was there until a theme sets them: one flat page, the brand's button, no transition.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { core } from './helpers.ts';

test('the sheet, the main button and the motion change nothing for a theme that does not set them', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    const was = compileTheme(core.tokens, core.resolver, f.theme, 'light', 'comfortable', f.packTheme);
    assert.deepEqual([was['sheet.frame'], was['sheet.background'], was['sheet.radius'], was['sheet.margin'], was['motion.quick']], [was['color.surface.base'], was['color.surface.base'], '0px', '0px', '0ms'], `ONE FLAT PAGE: ${name}`);
    assert.deepEqual(['background', 'hover', 'active', 'text'].map((k) => was[`button.primary.${k}`]), ['primary', 'primaryHover', 'primaryActive', 'onPrimary'].map((k) => was[`color.brand.${k}`]), `THE BRAND'S BUTTON: ${name}`);
  }
});

test('a main button whose text cannot be read on its fill is refused', () => {
  const errors = validateTheme(core.tokens, core.resolver, { set: { 'button.primary.background': '#f0f0f0' } });
  assert.ok(errors.some((e) => JSON.stringify(e).includes('button.primary.background')), 'THE MAIN BUTTON IS READABLE');
});
