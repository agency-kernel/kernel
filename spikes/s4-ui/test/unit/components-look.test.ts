// The parts of a control (ds-components): the classic look draws each as before, Modern gives each its own fill, and a
// label stays readable (WCAG AA) on every fill a state or a tone puts behind it, in every scheme, whatever the
// agency's colour.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { compileTheme, contrast, listTenants, loadTenant } from '@s4/compiler';
import { core } from './helpers.ts';

const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const COLOURS = ['#b4441f', '#0f766e', '#1f55c9', '#8b2a86', '#b84800', '#ffe600', '#ffffff', '#000000'];
const modern = (color: string, scheme = 'light') => compileTheme(core.tokens, core.resolver, { look: 'modern', brand: { color } }, scheme, 'comfortable');
/** The new parts and what the renderers drew before they were named. */
const WAS: Record<string, string> = {
  'field.hover': 'field.border', 'field.label.weight': 'font.weight.regular',
  'pill.success': 'pill.background', 'pill.warning': 'pill.background', 'pill.danger': 'pill.background', 'pill.info': 'pill.background', 'pill.weight': 'font.weight.regular',
  'state.hover': 'color.surface.clear', 'state.pressed': 'color.surface.clear', 'state.busy': 'space.0',
  'choice.background': 'color.surface.base', 'choice.border': 'color.surface.border', 'choice.padding': 'space.0', 'choice.radius': 'radius.card', 'choice.item.radius': 'radius.none', 'choice.text': 'color.text.default', 'choice.mode.background': 'color.surface.clear',
  'choice.current.background': 'color.brand.primary', 'choice.current.text': 'color.brand.onPrimary', 'choice.current.shadow': 'shadow.none',
  'choice.picked.background': 'color.brand.primary', 'choice.picked.text': 'color.brand.onPrimary',
  'dialog.border': 'color.surface.border', 'dialog.radius': 'radius.card', 'dialog.padding': 'space.4', 'drawer.border': 'color.surface.border', 'drawer.radius': 'radius.none',
  'menu.border': 'color.surface.border', 'menu.current': 'color.brand.soft',
};

test('the classic look draws every part as before', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      for (const [part, was] of Object.entries(WAS)) assert.equal(t[part], t[was], `THE CLASSIC LOOK KEEPS ITS PARTS: ${name} ${scheme} ${part}`);
    }
  }
});

/** A state colour (`rgb(r g b / a)`) drawn over a fill. */
function over(fill: string, state: string): string {
  const [r, g, b, a] = state.match(/[\d.]+/g)!.map(Number);
  const under = [1, 3, 5].map((i) => parseInt(fill.slice(i, i + 2), 16));
  return `#${[r, g, b].map((v, i) => Math.round(v * a + under[i] * (1 - a)).toString(16).padStart(2, '0')).join('')}`;
}

test('Modern: a label stays readable on every state and tone, whatever the agency\'s colour', () => {
  for (const color of COLOURS)
    for (const scheme of SCHEMES) {
      const t = modern(color, scheme);
      const reads = (text: string, fill: string, what: string) => {
        const ratio = contrast(text, fill);
        assert.ok(ratio >= 4.5, `READABLE IN EVERY STATE: ${color} ${scheme} ${what} ${ratio.toFixed(2)}`);
      };
      for (const state of ['state.hover', 'state.pressed'])
        for (const [text, fill] of [['button.text', 'button.background'], ['choice.text', 'choice.background'], ['color.text.default', 'color.surface.raised'], ['color.text.default', 'color.surface.base'], ['color.brand.onSecondary', 'color.brand.secondary'], ['color.status.danger', 'button.background']])
          reads(t[text], over(t[fill], t[state]), `${text} on ${fill} ${state}`);
      for (const tone of ['success', 'warning', 'danger', 'info']) reads(t[`color.status.${tone}`], t[`pill.${tone}`], `a ${tone} pill`);
      for (let n = 1; n <= 8; n++) reads(t[`color.category.${n}`], t['pill.background'], `a category ${n} pill`);
      reads(t['choice.current.text'], t['choice.current.background'], 'the chosen option');
      assert.notEqual(t['choice.current.background'], t['choice.background'], 'the chosen option stands out');
    }
});

test('the classic look: an agency that colours its main button alone keeps its brand colour on what is chosen', () => {
  const t = compileTheme(core.tokens, core.resolver, { set: { 'button.primary.background': '#123456', 'button.primary.text': '#ffffff' } }, 'light', 'comfortable');
  assert.deepEqual([t['choice.picked.background'], t['choice.current.background']], [t['color.brand.primary'], t['color.brand.primary']], 'THE CHOSEN KEEPS THE BRAND COLOUR');
  for (const f of ['web/src/styles.css', 'web/src/shell/search.css'])
    for (const line of readFileSync(new URL(`../../${f}`, import.meta.url), 'utf8').split('\n'))
      if (/^\.(radios|seg|pager|search-hit)\b.*\[aria-(checked|pressed|current|selected)=/.test(line)) assert.doesNotMatch(line, /--button-primary/, `THE CHOSEN KEEPS THE BRAND COLOUR: ${line}`);
});
