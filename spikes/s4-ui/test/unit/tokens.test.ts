// Token tiers and the dark pass (UI conception 4.2): reference -> system -> component. The reference tier is the raw
// palette; system tokens (what renderers read) alias it per scheme, and every system colour or shadow has a dark
// value; component tokens alias system tokens. Renderers read no reference token and no raw colour. Every
// text/background and tone pair keeps WCAG AA (4.5:1) in light, dark and high contrast, for every fixture tenant.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { CLEAR_GROUNDS, compileTheme, contrast, contrastPairs, listTenants, loadTenant, themePairs, tierOf, tokenDefs, validateTheme } from '@s4/compiler';
import { TONE_NAMES, TONE_TOKENS } from '@s4/runtime';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const defs = tokenDefs(core.tokens);
const tier = (n: string) => tierOf(n, core.resolver);
const alias = (v: unknown) => (typeof v === 'string' && /^\{([^}]+)\}$/.exec(v)?.[1]) || null;
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const AA = core.resolver.constraints.min_contrast.text;

test('every token has one tier; reference tokens are literal values, system colours alias the reference tier', () => {
  const bad: string[] = [];
  for (const [n, d] of Object.entries(defs)) {
    const a = alias(d.$value);
    if (tier(n) === 'reference' && a) bad.push(`${n}: a reference token aliases ${a}`);
    if (tier(n) === 'system' && d.$type === 'color' && !(a && tier(a) === 'reference')) bad.push(`${n}: a system colour must alias the reference palette`);
    // a part's state (an expanded menu group, G-PCL-8) may alias the same part's resting token, itself aliasing a
    // system token: the state then follows what a pack or tenant sets for the part, unless set itself. A small part has
    // its states beside its values (`field.hover` follows `field.border`, `pill.success` follows `pill.background`)
    const part = (x: string) => x.split('.').slice(0, ['field', 'pill'].includes(x.split('.')[0]) ? 1 : 2).join('.');
    const restingOk = (x: string) => tier(x) === 'component' && part(x) === part(n) && x !== n && (alias(defs[x]?.$value) ?? '') !== '' && tier(alias(defs[x].$value)!) === 'system';
    if (tier(n) === 'component' && !(a && (tier(a) === 'system' || restingOk(a)))) bad.push(`${n}: a component token must alias a system token (or its own part's resting token)`);
    if (a && !(a in defs)) bad.push(`${n}: aliases unknown ${a}`);
  }
  assert.deepEqual(bad, []);
  assert.ok(Object.keys(defs).some((n) => tier(n) === 'reference') && Object.keys(defs).some((n) => tier(n) === 'component'));
});

test('dark pass: every system colour and shadow has a dark value, and dark colours alias the reference palette', () => {
  const dark = core.resolver.modifiers.scheme.dark;
  const missing = Object.entries(defs).filter(([n, d]) => tier(n) === 'system' && ['color', 'shadow'].includes(d.$type) && !(n in dark)).map(([n]) => n);
  assert.deepEqual(missing, []);
  for (const scheme of SCHEMES)
    for (const [n, v] of Object.entries<any>(core.resolver.modifiers.scheme[scheme]))
      if (defs[n]?.$type === 'color') assert.equal(tier(alias(v) ?? ''), 'reference', `${scheme} ${n}: ${v}`);
  // a scheme value never names a reference or component token as its own name
  for (const scheme of SCHEMES) for (const n of Object.keys(core.resolver.modifiers.scheme[scheme])) assert.equal(tier(n), 'system', `${scheme} sets ${n}`);
});

test('tones resolve through the tiers: each names a system colour that differs between light and dark', () => {
  const light = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  const dark = compileTheme(core.tokens, core.resolver, { set: {} }, 'dark', 'comfortable');
  for (const t of TONE_NAMES) {
    const tok = TONE_TOKENS[t].token;
    assert.equal(tier(tok), 'system', t);
    assert.match(light[tok], /^#[0-9a-f]{6}$/i, `${t} light`);
    assert.notEqual(light[tok], dark[tok], `${t} has its own dark value`);
  }
});

/** Every pair, every scheme, every fixture tenant: [tenant, scheme, pair, ratio] under AA. */
function lowContrast(): string[] {
  const low: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      for (const [fg, bg] of themePairs(t, contrastPairs(core.tokens))) {
        const r = contrast(t[fg], t[bg]);
        if (!(r >= AA)) low.push(`${name} ${scheme} ${fg}/${bg} ${r.toFixed(2)}`);
      }
    }
  }
  return low;
}

test('WCAG AA for text and tone pills in light, dark and high contrast, for all four fixture tenants', () => {
  assert.equal(listTenants().length, 4);
  for (const t of TONE_NAMES) for (const bg of ['color.surface.base', 'color.surface.raised', 'pill.background']) assert.ok(contrastPairs(core.tokens).some(([f, b]) => f === TONE_TOKENS[t].token && b === bg), `${t} on ${bg} is checked`);
  assert.deepEqual(lowContrast(), []);
});

function files(p: string, exts: string[]): string[] {
  if (statSync(p).isFile()) return [p];
  return readdirSync(p).flatMap((n) => (['node_modules', 'dist', 'out', 'harness'].includes(n) ? [] : files(join(p, n), exts))).filter((f) => exts.some((e) => f.endsWith(e)));
}

const TOKEN_PIPELINE = ['native/src/theme/portable.ts', 'native/src/theme/theme.test.ts'];

test('renderers read system and component tokens only: no reference token, no raw colour (web and native)', () => {
  const bad: string[] = [];
  for (const f of [...files(join(SPIKE, 'web', 'src'), ['.css', '.tsx', '.ts']), ...files(join(SPIKE, 'native', 'src'), ['.tsx', '.ts']), join(SPIKE, 'native', 'App.tsx')]) {
    const text = readFileSync(f, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    const rel = f.slice(SPIKE.length + 1);
    if (/--ref-|['"`]ref\./.test(text)) bad.push(`${rel}: reads a reference token`);
    // the native token converter writes colour values from tokens (as the compiler does for the web), and its test
    // plants them; the theme's React code (context, Icon) and the Paper and NativeWind mappings are still scanned
    if (TOKEN_PIPELINE.includes(rel)) continue;
    if (!f.endsWith('.css')) for (const m of text.matchAll(/['"`]#[0-9a-fA-F]{3,8}['"`]|\b(rgb|rgba|hsl|hsla|oklch)\(/g)) bad.push(`${rel}: raw colour ${m[0]}`);
  }
  assert.deepEqual(bad, []);
});

test('the contrast pairs come from the token set: each colour names what it must stay readable on', () => {
  const pairs = contrastPairs(core.tokens).map(([f, b]) => `${f}/${b}`);
  for (const p of ['color.brand.onPrimary/color.brand.primaryHover', 'color.brand.onPrimary/color.brand.primaryActive', 'color.brand.onTertiary/color.brand.tertiary', 'color.text.heading/color.surface.base', 'color.text.inverse/color.text.default', 'color.status.onDanger/color.status.dangerSoft'])
    assert.ok(pairs.includes(p), p);
  // a pack whose hover colour loses its text is refused at publish
  const codes = validateTheme(core.tokens, core.resolver, { set: {} }, { set: { 'ref.color.primary.700': '#e8eefc' } }).map((e) => `${e.code}:${e.params.pair}`);
  assert.ok(codes.includes('ui.theme.contrast_low:color.brand.onPrimary/color.brand.primaryHover'), codes.join(' '));
});

// Component tokens for the shell and block chrome (navigation, tabs, tables, buttons, tiles, panels): each
// defaults to the system token the renderer read before it existed, so a tenant that sets none of them renders as
// before; a pack reaches another look by values alone.
const REPLACED: Record<string, string> = {
  'nav.group.text': 'color.text.muted',
  'nav.item.current.background': 'color.brand.primary',
  'nav.item.current.text': 'color.brand.onPrimary',
  'tab.strip.border': 'color.surface.border',
  'tab.text': 'color.text.muted',
  'tab.active.text': 'color.text.default',
  'tab.active.indicator': 'color.brand.primary',
  'table.header.text': 'color.text.muted',
  'table.header.rule': 'color.surface.border',
  'table.row.divider': 'color.surface.border',
  'button.background': 'color.surface.base',
  'button.border': 'color.surface.border',
  'button.text': 'color.text.default',
  'tile.border': 'color.surface.border',
  'tile.value.text': 'color.text.default',
  'tile.label.text': 'color.text.muted',
  'tile.label.size': 'font.size.body',
  'tile.label.weight': 'font.weight.regular',
  'tile.icon.icon': 'color.text.default',
  'panel.background': 'color.surface.raised',
};
const CLEAR = ['nav.group.background', 'nav.group.border', 'tab.border', 'tab.background', 'tab.active.background', 'table.frame.border', 'tile.icon.background'];
// a radius on the icon itself would clip its strokes at the corners (an inline SVG is clipped to its rounded box)
const ZERO = ['nav.group.padding', 'table.frame.radius', 'tab.radius', 'tile.icon.padding', 'tile.icon.radius'];

test('component chrome tokens default to what the renderer read before them, for every fixture tenant and scheme', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      for (const [tok, was] of Object.entries(REPLACED)) if (t[tok] !== t[was]) diff.push(`${name} ${scheme} ${tok}=${t[tok]} was ${was}=${t[was]}`);
      for (const tok of CLEAR) if (t[tok] !== 'transparent') diff.push(`${name} ${scheme} ${tok}=${t[tok]} is drawn`);
      for (const tok of ZERO) if (t[tok] !== '0px') diff.push(`${name} ${scheme} ${tok}=${t[tok]}`);
      if (t['table.header.ruleWidth'] !== '1px' || t['font.label.transform'] !== 'none' || t['font.label.tracking'] !== '0em') diff.push(`${name} ${scheme} label or rule changed`);
    }
  }
  assert.deepEqual(diff, []);
  // a pack that sets a system colour directly moves the parts that default to it
  const own = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable', { set: { 'color.surface.raised': '#fafafa', 'color.text.muted': '#5b6472' } });
  assert.equal(own['panel.background'], '#fafafa');
  assert.equal(own['tab.text'], '#5b6472');
});

test('component chrome pairs: each text colour is checked on its own ground, and a clear ground on every surface under it', () => {
  const pairs = contrastPairs(core.tokens).map(([f, b]) => `${f}/${b}`);
  for (const p of ['nav.group.text/nav.group.background', 'nav.item.current.text/nav.item.current.background', 'tab.text/tab.background', 'tab.active.text/tab.active.background', 'table.header.text/color.surface.raised', 'button.text/button.background', 'color.status.danger/button.background', 'tile.value.text/color.surface.raised', 'tile.label.text/color.surface.raised', 'tile.icon.icon/tile.icon.background', 'color.text.default/panel.background', 'color.text.muted/panel.background'])
    assert.ok(pairs.includes(p), p);
  const t = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  const checked = themePairs(t, contrastPairs(core.tokens)).map(([f, b]) => `${f}/${b}`);
  for (const g of CLEAR_GROUNDS) assert.ok(checked.includes(`tab.active.text/${g}`), `clear tab ground checks ${g}`);
  assert.ok(!checked.includes('tab.active.text/tab.active.background'), 'a clear ground is not itself a colour to read on');
  const codes = (pack: any) => validateTheme(core.tokens, core.resolver, { set: {} }, pack).map((e) => `${e.code}:${e.params.scheme}:${e.params.pair}`);
  // with no fill, the tab's text must hold on the surfaces under it
  assert.ok(codes({ set: { 'tab.text': '#f5f6f8' } }).includes('ui.theme.contrast_low:light:tab.text/color.surface.raised'));
  // a filled group: white on a light orange fails on its own fill, dark text on it passes
  assert.ok(codes({ set: { 'nav.group.background': '#ff8c42', 'nav.group.text': '#ffffff' } }).includes('ui.theme.contrast_low:light:nav.group.text/nav.group.background'));
  assert.deepEqual(codes({ set: { 'nav.group.background': '#ff8c42', 'nav.group.text': '#1a2f4a' }, schemes: { dark: { 'nav.group.background': '#ff8c42', 'nav.group.text': '#1a2f4a' } } }).filter((c) => c.includes('nav.group')), []);
  // a panel with no tint is not a colour to read on: what shows through it is checked
  assert.deepEqual(codes({ set: { 'panel.background': 'transparent' } }), []);
  // a tinted panel must keep body text readable
  assert.ok(codes({ set: { 'panel.background': '#475467' } }).includes('ui.theme.contrast_low:light:color.text.default/panel.background'));
});

// Field tokens (lane KT): every form input (text, select, text area) reads `field.*`, each defaulting to what the
// input rule read before, in every density, so a tenant that sets none renders as before.
const FIELD_WAS: Record<string, string> = {
  'field.height': 'control.height.md',
  'field.radius': 'radius.sm',
  'field.paddingX': 'space.2',
  'field.paddingY': 'space.0',
  'field.border': 'color.surface.border',
  'field.background': 'color.surface.base',
};
const DENSITIES = Object.keys(core.resolver.modifiers.density);

test('field tokens default to what form inputs read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(FIELD_WAS)) if (t[tok] !== t[was]) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${t[was]}`);
      }
  }
  assert.deepEqual(diff, []);
  assert.equal(compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable')['field.paddingY'], '0px');
});

test('an alias follows density: a token naming a density-changed token takes its density value', () => {
  const at = (density: string, overlay: any = { set: {} }) => compileTheme(core.tokens, core.resolver, overlay, 'light', density);
  assert.equal(at('compact')['field.height'], at('compact')['control.height.md'], 'compact field height');
  assert.equal(at('spacious')['field.height'], '48px', 'spacious field height');
  assert.equal(at('compact')['field.paddingX'], at('compact')['space.2'], 'scaled space reaches the alias');
  assert.notEqual(at('compact')['field.paddingX'], at('comfortable')['field.paddingX']);
  // a tenant aliasing another density token follows that one; a literal value stays as set
  assert.equal(at('compact', { set: { 'field.paddingX': '{space.4}' } })['field.paddingX'], at('compact')['space.4']);
  assert.equal(at('compact', { set: { 'field.height': '36px' } })['field.height'], '36px');
});

test('a tenant overlay or a pack restyles every form input through the field tokens; unknown names are refused', () => {
  const set = { 'field.radius': '{radius.lg}', 'field.height': '44px', 'field.paddingX': '{space.3}', 'field.paddingY': '{space.1}', 'field.border': '{color.text.muted}', 'field.background': '{color.surface.raised}' };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual([t['field.height'], t['field.radius'], t['field.paddingX'], t['field.paddingY'], t['field.border'], t['field.background']], ['44px', '12px', '12px', '4px', '#475467', '#f5f6f8']);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }, undefined), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'field.shadow': '0 0 0 1px red' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:field.shadow'), codes.join(' '));
});

test('field text pair: input text must stay readable on the field background', () => {
  assert.ok(contrastPairs(core.tokens).some(([f, b]) => f === 'color.text.default' && b === 'field.background'), 'color.text.default/field.background is checked');
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'field.background': '#475467' } }).map((e) => `${e.code}:${e.params.scheme}:${e.params.pair}`);
  assert.ok(codes.includes('ui.theme.contrast_low:light:color.text.default/field.background'), codes.join(' '));
});

test('form inputs read the field tokens in the web renderer', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const rule = /\.app :is\(input, select, textarea\):not\(\[type='checkbox'\]\):not\(\[type='radio'\]\) \{([^}]*)\}/.exec(css)?.[1] ?? '';
  for (const decl of ['background: var(--field-background)', 'padding: var(--field-paddingY) var(--field-paddingX)', 'min-height: var(--field-height)', 'border: 1px solid var(--field-border)', 'border-radius: var(--field-radius)'])
    assert.ok(rule.split(';').map((d) => d.trim()).includes(decl), `form input rule has ${decl}`);
  assert.match(css, /\.app textarea \{ padding: max\(var\(--field-paddingY\), var\(--space-2\)\) var\(--field-paddingX\); \}/, 'text area padding reads the field tokens');
});

test('G-PCL-8: a part state token follows the part\'s resting value a pack sets, unless set itself', () => {
  const t = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable', { set: { 'nav.group.background': '#fff1e8', 'nav.group.text': '#b84800' }, schemes: {}, sizes: {} });
  assert.deepEqual([t['nav.group.expanded.background'], t['nav.group.expanded.text']], [t['nav.group.background'], t['nav.group.text']]);
  const own = compileTheme(core.tokens, core.resolver, { set: { 'nav.group.expanded.background': '#e65a1a' } }, 'light', 'comfortable', { set: { 'nav.group.background': '#fff1e8' }, schemes: {}, sizes: {} });
  assert.notEqual(own['nav.group.expanded.background'], own['nav.group.background']);
});
