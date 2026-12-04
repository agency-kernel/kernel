// The native themes (lane KN-1): NativeWind v5 variables and the react-native-paper theme come from the same DTCG token
// file, a token change shows in both, a token the native theme does not know fails the build, the system tier holds
// only platform-neutral values, and every registry icon has its Lucide icon.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { compile } from 'tailwindcss';
import { compileTheme, loadCore, loadTenant, resolveTokens, tokenDefs } from '@s4/compiler';
import { ICON_SHAPES } from '@s4/runtime';
import { buildNativeThemes, generatedFiles } from './build.ts';
import { main as generate } from './generate.ts';
import { LUCIDE } from './icon-names.ts';
import { cssVariable, nativeWindVariables } from './nativewind.ts';
import { PAPER_COLORS, PAPER_ELEVATION, PAPER_TYPE, paperTheme } from './paper.ts';
import { nativeTokens, TokenError } from './tokens.ts';

const HERE = import.meta.dirname;
const core = loadCore();
const clone = <T,>(v: T): T => structuredClone(v);
const req = createRequire(join(HERE, '..', '..', 'package.json'));

test('the committed generated files are what the generator writes from the token file', () => {
  const files = generatedFiles(buildNativeThemes(core.tokens, core.resolver));
  for (const [rel, content] of Object.entries(files)) assert.equal(readFileSync(join(HERE, rel), 'utf8'), content, `${rel} is stale: npm run theme:native`);
  assert.equal(generate(['--check']), 0);
});

test('a token change shows in both the NativeWind and the Paper theme', () => {
  const before = buildNativeThemes(core.tokens, core.resolver);
  const tokens = clone(core.tokens);
  tokens.ref.color.primary['600'].$value = { colorSpace: 'srgb', hex: '#123456' };
  tokens.font.size.body.$value = { value: 17, unit: 'px' };
  tokens.color.surface.raised.$value = '{ref.color.neutral.100}';
  const after = buildNativeThemes(tokens, core.resolver);
  // the check can fail: the unchanged build has other values
  assert.notEqual(before.paper.light.colors.primary, '#123456');
  assert.ok(!before.css.includes('--color-brand-primary: #123456;'));
  // NativeWind: the stylesheet and the run-time variables
  assert.ok(after.css.includes('--color-brand-primary: #123456;'), 'brand primary in the NativeWind stylesheet');
  assert.ok(after.css.includes('--text-body: 17px;'), 'body size in the NativeWind stylesheet');
  assert.ok(after.css.includes('--color-surface-raised: #f5f5f6;'), 'an alias change in the NativeWind stylesheet');
  const vars = nativeWindVariables(after.sets['light-compact'], after.componentGroups);
  assert.equal(vars['--color-brand-primary'], '#123456');
  // Paper
  assert.equal(after.paper.light.colors.primary, '#123456');
  assert.equal(after.paper.light.fonts.bodyLarge.fontSize, 17);
  assert.equal(after.paper.light.colors.surfaceVariant, '#f5f5f6');
  // component tokens follow the system token they alias, in both
  assert.ok(after.css.includes('--color-nav-item-current-background: #123456;'));
  assert.equal(after.paper.light.colors.primary, after.sets['light-comfortable'].values['nav.item.current.background']);
  // a system token's own alias (no other token shares the change): both themes move, the tokens beside it do not
  const system = clone(core.tokens);
  system.color.brand.primary.$value = '{ref.color.tertiary.700}';
  const moved = buildNativeThemes(system, core.resolver);
  assert.ok(moved.css.includes('--color-brand-primary: #0e7c86;'));
  assert.equal(moved.paper.light.colors.primary, '#0e7c86');
  assert.equal(moved.paper.light.colors.onPrimaryContainer, before.paper.light.colors.onPrimaryContainer);
  assert.ok(moved.css.includes(`--color-link: ${before.sets['light-comfortable'].values['color.link']};`));
});

test('every native token is a NativeWind variable, and every Paper slot reads a token of the file', () => {
  const t = buildNativeThemes(core.tokens, core.resolver);
  for (const set of Object.values(t.sets)) {
    const vars = nativeWindVariables(set, t.componentGroups);
    const missing = Object.entries(set.values).filter(([n, v]) => v !== null && !(cssVariable(n, set.types[n], t.componentGroups) in vars));
    assert.deepEqual(missing, [], `${set.scheme}-${set.density}`);
  }
  const names = new Set(Object.keys(t.sets['light-comfortable'].values));
  const read = [...Object.values(PAPER_COLORS), ...Object.values(PAPER_ELEVATION), ...Object.values(PAPER_TYPE).flatMap((s) => Object.values(s))];
  assert.deepEqual(read.filter((n) => !names.has(n)), []);
  // the dark Paper theme is dark and reads the dark tokens
  assert.equal(t.paper.dark.dark, true);
  assert.equal(t.paper.dark.colors.background, t.sets['dark-comfortable'].values['color.surface.base']);
  assert.notEqual(t.paper.dark.colors.background, t.paper.light.colors.background);
});

test('a token the native theme does not know fails the build', () => {
  // a new token group with no NativeWind namespace
  const added = clone(core.tokens);
  added.motion = { duration: { fast: { $type: 'dimension', $value: { value: 120, unit: 'px' } } } };
  assert.throws(() => buildNativeThemes(added, core.resolver), (e: unknown) => e instanceof TokenError && /motion\.duration\.fast: unknown token/.test(e.message));
  // a token type the native theme cannot convert
  const typed = clone(core.tokens);
  typed.font.lineHeight.body = { $type: 'cubicBezier', $value: [0, 0, 1, 1] };
  assert.throws(() => buildNativeThemes(typed, core.resolver), (e: unknown) => e instanceof TokenError && /font\.lineHeight\.body: unknown token type cubicBezier/.test(e.message));
  // a Paper slot that reads a token the file does not have
  const set = buildNativeThemes(core.tokens, core.resolver).sets['light-comfortable'];
  assert.throws(
    () => paperTheme(set, { colors: { ...PAPER_COLORS, primary: 'color.brand.nope' }, elevation: PAPER_ELEVATION, type: PAPER_TYPE }),
    (e: unknown) => e instanceof TokenError && /color\.brand\.nope: unknown token/.test(e.message),
  );
  // a removed token that Paper reads
  const removed = clone(core.tokens);
  delete removed.color.status.dangerSoft;
  assert.throws(() => buildNativeThemes(removed, core.resolver), (e: unknown) => e instanceof TokenError && /color\.status\.dangerSoft: unknown token/.test(e.message));
  // and the generator exits non-zero on it (the build step fails)
  assert.equal(generate(['--check']), 0);
});

test('no web-only values in the system tier: the core file is DTCG only, for every scheme and density', () => {
  // strict is what the generator runs; it passed above for every set. A CSS string in the token file fails it:
  for (const [path, value] of [
    [['shadow', 'raised'], '0 1px 2px rgb(16 24 40 / 0.08)'],
    [['ref', 'color', 'scrim', 'light'], 'rgb(16 24 40 / 0.45)'],
    [['space', '4'], 'calc(1rem + 2px)'],
    [['font', 'size', 'body'], '16px'],
  ] as [string[], string][]) {
    const t = clone(core.tokens);
    let node: any = t;
    for (const k of path) node = node[k];
    node.$value = value;
    assert.throws(() => buildNativeThemes(t, core.resolver), (e: unknown) => e instanceof TokenError && /is not platform-neutral/.test(e.message), path.join('.'));
  }
  // the scheme and density layers are DTCG too
  const r = clone(core.resolver);
  r.modifiers.scheme.dark['shadow.raised'] = '0 1px 2px rgb(0 0 0 / 0.4)';
  assert.throws(() => buildNativeThemes(core.tokens, r), /shadow\.raised: shadow .* is not platform-neutral/);
  // every value of every system token is typed: no string other than an alias or a keyword
  const strings = Object.entries(tokenDefs(core.tokens)).filter(([, d]) => typeof d.$value === 'string' && !/^\{[^}]+\}$/.test(d.$value) && d.$type !== 'string');
  assert.deepEqual(strings, []);
});

test('the web theme is unchanged: the typed shadows, scrim and clear colour compile to the CSS the web read before', () => {
  const light = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  const dark = compileTheme(core.tokens, core.resolver, { set: {} }, 'dark', 'compact');
  assert.equal(light['shadow.raised'], '0 1px 2px rgb(16 24 40 / 0.08)');
  assert.equal(light['shadow.overlay'], '0 8px 24px rgb(16 24 40 / 0.18)');
  assert.equal(light['color.overlay.scrim'], 'rgb(16 24 40 / 0.45)');
  assert.equal(light['color.surface.clear'], 'transparent');
  assert.equal(dark['shadow.raised'], '0 1px 2px rgb(0 0 0 / 0.4)');
  assert.equal(dark['color.overlay.scrim'], 'rgb(0 0 0 / 0.6)');
  assert.equal(dark['control.height.md'], '32px');
  assert.equal(dark['space.4'], '12px');
});

test('a pack overlay in the older CSS forms (rgb colours, box-shadow strings) reads the same as its DTCG form', () => {
  const pack = loadTenant('oakridge-tutoring').packTheme;
  assert.ok(typeof pack.set['shadow.raised'] === 'string', 'the tutoring pack still writes CSS shadows');
  assert.throws(() => buildNativeThemes(core.tokens, core.resolver, { pack }), TokenError, 'strict refuses them');
  const t = buildNativeThemes(core.tokens, core.resolver, { pack, strict: false });
  const raised = t.sets['light-comfortable'].values['shadow.raised'] as any;
  assert.equal(raised.boxShadow, '0px 1px 3px 0px rgba(43, 33, 27, 0.08)');
  assert.equal(raised.shadowColor, '#2b211b');
  assert.equal(raised.shadowOpacity, 0.08);
  assert.equal(t.sets['light-comfortable'].values['color.overlay.scrim'], 'rgba(43, 33, 27, 0.45)');
  // anything else is still refused
  const bad = { set: { 'color.brand.primary': 'var(--brand)' } };
  assert.throws(() => buildNativeThemes(core.tokens, core.resolver, { overlay: bad, strict: false }), /color\.brand\.primary: colour "var\(--brand\)" is not platform-neutral/);
});

test('the native token values are React Native values', () => {
  const t = nativeTokens(resolveTokens(core.tokens, core.resolver, { set: {} }, 'light', 'spacious'), 'light', 'spacious', { strict: true });
  assert.equal(t.values['space.4'], 20, 'density scales spacing, in dp');
  assert.equal(t.values['control.height.md'], 48);
  assert.equal(t.values['font.weight.strong'], '600');
  assert.equal(t.values['font.family.body'], 'Inter', 'the first named family; CSS generic families are fallbacks');
  assert.deepEqual(t.values['font.tracking.wide'], { em: 0.06 });
  assert.equal(t.values['color.surface.clear'], 'transparent');
  const shadow = t.values['shadow.overlay'] as any;
  assert.deepEqual(shadow.shadowOffset, { width: 0, height: 8 });
  assert.equal(shadow.shadowRadius, 12);
  assert.equal(t.values['font.label.transform'], 'none');
});

test('the NativeWind stylesheet gives Tailwind v4 utilities that read the token variables', async () => {
  const css = readFileSync(join(HERE, 'generated', 'tokens.css'), 'utf8');
  const tw = await compile(`@import "tailwindcss/theme.css" layer(theme);\n@import "tailwindcss/utilities.css" layer(utilities);\n${css}`, {
    base: HERE,
    loadStylesheet: async (id: string, base: string) => {
      const path = req.resolve(id);
      return { path, base: dirname(path), content: readFileSync(path, 'utf8') };
    },
  });
  const out = tw.build(['bg-surface-base', 'text-text-default', 'p-4', 'rounded-card', 'text-body', 'font-body', 'shadow-raised', 'bg-nav-item-current-background']);
  for (const [cls, rule] of [
    ['bg-surface-base', 'background-color: var(--color-surface-base)'],
    ['text-text-default', 'color: var(--color-text-default)'],
    ['p-4', 'padding: var(--spacing-4)'],
    ['rounded-card', 'border-radius: var(--radius-card)'],
    ['text-body', 'font-size: var(--text-body)'],
    ['font-body', 'font-family: var(--font-body)'],
    ['bg-nav-item-current-background', 'background-color: var(--color-nav-item-current-background)'],
  ])
    assert.ok(new RegExp(`\\.${cls} \\{[^}]*${rule.replace(/[()]/g, '\\$&')}`).test(out), `${cls} → ${rule}`);
  assert.ok(/\.shadow-raised \{/.test(out), 'shadow-raised');
});

test('every registry icon has its Lucide icon in lucide-react-native, and the component is that icon', () => {
  assert.deepEqual(Object.keys(LUCIDE).sort(), Object.keys(ICON_SHAPES).sort(), 'one Lucide icon per registry name');
  const missing = Object.values(LUCIDE).filter((k) => {
    try {
      return !existsSync(req.resolve(`lucide-react-native/icons/${k}`));
    } catch {
      return true;
    }
  });
  assert.deepEqual(missing, []);
  const pascal = (k: string) => k.split('-').map((p) => p[0].toUpperCase() + p.slice(1)).join('');
  const src = readFileSync(join(HERE, 'Icon.tsx'), 'utf8');
  const table = Object.fromEntries([...src.matchAll(/^  '([a-z0-9-]+)': ([A-Za-z0-9]+),$/gm)].map((m) => [m[1], m[2]]));
  assert.deepEqual(table, Object.fromEntries(Object.entries(LUCIDE).map(([r, k]) => [r, pascal(k)])));
});
