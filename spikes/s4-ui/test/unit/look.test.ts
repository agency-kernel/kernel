// The Modern look (ds-foundations): a complete look an agency chooses, giving its colour, a second one and a font; no
// other value of its pack or its own shows. Its tones are computed when the theme is built, so web and native read the
// same plain values, and every one is readable (WCAG AA) whatever the agency's colour. The classic look is untouched.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { buildBundle, CLASSIC_BRAND, compileScreen, compileTheme, contrast, FIXTURES, fontFaceCss, fontsOf, layersOf, listTenants, loadTenant, mix, resolveTokens, sizesOf, tokenDefs, validateTheme } from '@s4/compiler';
import { Look, PackTheme, ThemeOverlay } from '@s4/schema';
import { readsValues, swatch } from '../../console/src/theme-model.ts';
import { buildNativeThemes } from '../../native/src/theme/build.ts';
import { core } from './helpers.ts';

const { tokens, resolver } = core;
const SPIKE = join(import.meta.dirname, '..', '..');
const modern = resolver.looks.modern;
/** The five colours the owner's design was drawn and checked with, then ones an agency may still give. */
const DRAWN = ['#b4441f', '#0f766e', '#1f55c9', '#8b2a86', '#b84800'];
const HARD = ['#ffe600', '#ffffff', '#000000', '#7fffd4', '#0a1a4a', '#ff8c42', '#808080'];
const SCHEMES = Object.keys(resolver.modifiers.scheme);
const defs = tokenDefs(tokens);
const theme = (color: string, scheme = 'light', extra: any = {}, pack?: any, size?: string) => compileTheme(tokens, resolver, { look: 'modern', brand: { color }, ...extra }, scheme, 'comfortable', pack, size);

/** A pack in the old look that sets every token it can: none of it may show in Modern. */
const OLD: Record<string, unknown> = Object.fromEntries(
  Object.entries(defs).map(([k, d]) => [k, ({ color: '#ff8c00', dimension: '37px', duration: '999ms', fontWeight: 300, number: 9, shadow: '0 9px 9px #ff8c00', fontFamily: ['Oldface', 'serif'] } as Record<string, unknown>)[d.$type] ?? d.$value]),
);

test('the looks the schema names are the ones the resolver holds, and classic', () => {
  assert.deepEqual([...Look.options].sort(), ['classic', ...Object.keys(resolver.looks)].sort());
  const ok = { format: 'ui/1', set: {}, defaults: { scheme: 'light', density: 'comfortable' } };
  assert.ok(ThemeOverlay.safeParse({ ...ok, look: 'modern', brand: { color: '#b4441f', second: '#0f766e', font: 'Brand Sans' } }).success);
  assert.ok(PackTheme.safeParse({ format: 'theme/1', set: {}, look: 'modern', brand: { color: '#b4441f' } }).success);
  for (const bad of [{ look: 'bold' }, { brand: { color: 'red' } }, { brand: { color: '#b44' } }, { brand: { font: 'x"; }' } }, { brand: { radius: '4px' } }]) assert.equal(ThemeOverlay.safeParse({ ...ok, ...bad }).success, false, JSON.stringify(bad));
});

test('in Modern no value of the pack or the agency shows, in any scheme or size', () => {
  const sizes = Object.fromEntries(['compact', 'medium', 'expanded', 'large', 'xlarge'].map((s) => [s, { ...OLD, schemes: { dark: OLD } }]));
  const old = { set: OLD, schemes: { light: OLD, dark: OLD, 'high-contrast': OLD }, sizes };
  for (const scheme of SCHEMES)
    for (const size of [undefined, 'compact', 'expanded']) {
      const clean = theme('#0f766e', scheme, {}, undefined, size);
      assert.deepEqual(theme('#0f766e', scheme, old, undefined, size), clean, `NO OLD AGENCY VALUE SHOWS IN MODERN: ${scheme} ${size}`);
      // only the pack's file holds old values
      assert.deepEqual(theme('#0f766e', scheme, {}, old, size), clean, `NO OLD PACK VALUE SHOWS IN MODERN: ${scheme} ${size}`);
      // and the same choice made in the pack's theme, with the agency giving nothing
      assert.deepEqual(compileTheme(tokens, resolver, { set: OLD }, scheme, 'comfortable', { ...old, look: 'modern', brand: { color: '#0f766e' } }, size), clean, `${scheme} ${size} by the pack`);
    }
});

test('in the classic look nothing changes: the choice, the brand and the look stay out of it', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    const layers = layersOf(resolver, f.theme, f.packTheme);
    assert.equal(layers.overlay, f.theme);
    assert.equal(layers.pack, f.packTheme);
    const was = compileTheme(tokens, resolver, f.theme, 'light', 'comfortable', f.packTheme);
    assert.deepEqual(compileTheme(tokens, resolver, { ...f.theme, look: 'classic', brand: { color: '#ff0000' } }, 'light', 'comfortable', { ...f.packTheme, look: 'modern' }), was, `THE CLASSIC LOOK IS UNCHANGED: ${name}`);
    // the parts Modern adds draw what was there: one flat page, the brand's button, no transition
    assert.deepEqual([was['sheet.frame'], was['sheet.background'], was['sheet.radius'], was['sheet.margin'], was['motion.quick']], [was['color.surface.base'], was['color.surface.base'], '0px', '0px', '0ms'], name);
    assert.deepEqual(['background', 'hover', 'active', 'text'].map((k) => was[`button.primary.${k}`]), ['primary', 'primaryHover', 'primaryActive', 'onPrimary'].map((k) => was[`color.brand.${k}`]), name);
  }
});

test('an agency gives its colour, a second one and a font, and sees them', () => {
  const t = theme('#b4441f', 'light', { brand: { color: '#b4441f', second: '#0f766e', font: 'Brand Sans' } });
  assert.deepEqual([t['color.brand.primary'], t['color.brand.secondary'], t['tab.active.indicator']], ['#b4441f', '#0f766e', '#b4441f']);
  assert.match(t['font.family.body'], /^"Brand Sans", "Schibsted Grotesk"/);
  assert.equal(theme('#b4441f')['color.brand.secondary'], '#b4441f', 'NO SECOND COLOUR: THE FIRST');
  // an agency's part of the brand adds to its pack's
  const both = compileTheme(tokens, resolver, { brand: { color: '#0f766e' } }, 'light', 'comfortable', { look: 'modern', brand: { color: '#b4441f', second: '#8b2a86' } });
  assert.deepEqual([both['color.brand.primary'], both['color.brand.secondary']], ['#0f766e', '#8b2a86']);
});

test('a theme that only says "modern" keeps the brand colours it had', () => {
  const colours = (overlay: any, pack?: any) => {
    const t = compileTheme(tokens, resolver, overlay, 'light', 'comfortable', pack);
    return [t['color.brand.primary'], t['color.brand.secondary']];
  };
  const set = { 'color.brand.primary': '#b4441f', 'color.brand.secondary': '#0f766e' };
  assert.deepEqual(colours({ look: 'modern', set }), ['#b4441f', '#0f766e'], 'ITS OWN COLOURS STAY');
  assert.deepEqual(colours({ look: 'modern' }, { set }), ['#b4441f', '#0f766e'], 'its pack\'s too');
  assert.deepEqual(colours({ look: 'modern', set, brand: { color: '#8b2a86' } }), ['#8b2a86', '#8b2a86'], 'A COLOUR IT NAMES STANDS ALONE');
  assert.deepEqual(colours({ set }, { look: 'modern', brand: { color: '#1f55c9' } }), ['#1f55c9', '#1f55c9'], 'also when its pack names it');
  // the palette under the brand colours, as most themes set them; each file of the repository keeps its own
  const palette = { 'ref.color.primary.600': '#b4441f', 'ref.color.secondary.700': '#0f766e' };
  assert.deepEqual(colours({ look: 'modern', set: palette }), ['#b4441f', '#0f766e'], 'A COLOUR SET ON THE PALETTE STAYS');
  assert.deepEqual(colours({ look: 'modern', set: { 'color.brand.primary': '{ref.color.accent.600}', 'ref.color.accent.600': '#b41' } }, { set: palette }), ['#bb4411', '#0f766e'], 'by another token\'s name, and short');
  assert.deepEqual(colours({ look: 'modern', schemes: { light: { 'color.brand.primary': '#8b2a86' } } }, { set: palette }), ['#8b2a86', '#0f766e'], 'and of the light scheme');
  for (const name of listTenants()) {
    const f = loadTenant(name);
    const [color] = colours({ ...f.theme, look: 'classic' }, f.packTheme);
    const names = f.theme?.brand?.color ?? f.packTheme?.brand?.color;
    const sets = JSON.stringify([f.theme?.set, f.packTheme?.set]).match(/color\.brand\.primary|ref\.color\.primary\.600/);
    // drawn as if it were named, so made readable where it was not
    if (sets && !names) assert.equal(colours({ ...f.theme, look: 'modern' }, f.packTheme)[0], colours({ look: 'modern', brand: { color } })[0], `ITS OWN COLOURS STAY: ${name}`);
  }
  // where the classic look takes them from, as the core tokens say
  const defs = tokenDefs(tokens);
  for (const [token, ref] of Object.values(CLASSIC_BRAND)) assert.equal(defs[token].$value, `{${ref}}`, token);
});

test('the tones are the design\'s mixes, computed as the browser computes color-mix in oklab', () => {
  // read from Chromium: `color-mix(in oklab, <colour> <part>%, <ground>)`
  const parts: [number, string][] = [[14, '#ffffff'], [74, '#ffffff'], [48, '#ffffff'], [20, '#100f0f'], [26, '#171616'], [6, '#0c0806']];
  const seen: Record<string, string> = {
    '#b4441f': '#f7e5df #cc775d #e1a795 #2d1a15 #3d231c #140b08',
    '#0f766e': '#e0ebe9 #5c9892 #96bcb7 #162120 #1d2d2b #0f0d0b',
    '#1f55c9': '#dee8fa #5884db #91b0ea #151d2f #1b2740 #0e0d0f',
    '#8b2a86': '#f0e1ee #ab64a5 #ca9ac5 #261724 #331e31 #120b0c',
    '#b84800': '#f8e6de #cf7a55 #e3a990 #2e1b14 #3d241a #150c07',
  };
  for (const color of DRAWN) assert.equal(parts.map(([n, ground]) => mix(color, n, ground)).join(' '), seen[color], color);
  const [light, dark] = [theme('#b4441f'), theme('#b4441f', 'dark')];
  assert.equal(light['sheet.frame'], mix('#b4441f', 14, '#ffffff'));
  assert.equal(light['color.brand.soft'], mix('#b4441f', 10, '#ffffff'));
  assert.equal(dark['sheet.frame'], mix('#b4441f', 20, '#100f0f'));
  assert.equal(dark['color.brand.primary'], mix('#b4441f', 74, '#ffffff'));
  assert.equal(dark['color.brand.onPrimary'], mix('#b4441f', 6, '#0c0806'), 'TEXT ON THE COLOUR IN DARK IS THE 6% MIX');
});

test('every agency colour is readable in every scheme and size: adjusted, never refused', () => {
  for (const color of [...DRAWN, ...HARD])
    assert.deepEqual(validateTheme(tokens, resolver, { look: 'modern', brand: { color, second: color } }).map((e) => JSON.stringify(e)), [], `EVERY AGENCY COLOUR IS READABLE: ${color}`);
  // a colour that already reads well is used as given; a pale one is darkened, and still the agency's hue
  for (const color of DRAWN) assert.equal(theme(color)['color.brand.primary'], color);
  assert.ok(contrast(theme('#ffe600')['color.brand.primary'], '#ffffff') >= 4.5);
});

test('every colour Modern sets for light has its dark value', () => {
  const alias = (v: unknown) => typeof v === 'string' && v.startsWith('{');
  const only = Object.keys(modern.set).filter((k) => defs[k].$type === 'color' && !k.startsWith('ref.') && !alias(modern.set[k]) && !(k in modern.schemes.dark));
  assert.deepEqual(only, [], 'EVERY LIGHT COLOUR HAS ITS DARK VALUE');
  for (const vals of [modern.set, ...Object.values<any>(modern.schemes), ...Object.values<any>(modern.sizes)]) assert.deepEqual(Object.keys(vals).filter((k) => !(k in defs)), []);
});

test('web and native show the same values: plain colours, no color-mix', () => {
  const overlay = { look: 'modern', brand: { color: '#0f766e' } };
  const native = buildNativeThemes(tokens, resolver, { overlay, strict: false });
  for (const scheme of ['light', 'dark']) {
    const web = compileTheme(tokens, resolver, overlay, scheme, 'comfortable');
    for (const [k, t] of Object.entries(resolveTokens(tokens, resolver, overlay, scheme, 'comfortable'))) {
      if (t.$type !== 'color') continue;
      const n = String(native.sets[`${scheme}-comfortable`].values[k]);
      if (/^#/.test(web[k])) assert.equal(n, web[k], `${scheme} ${k}`);
      assert.doesNotMatch(web[k], /mix|\$tone|object/i, k);
    }
  }
});

test('text in the agency\'s colour is readable on the page and on a raised part, whatever the colour', () => {
  const steps = ['00', '33', '66', '99', 'cc', 'ff'];
  const sweep = steps.flatMap((r) => steps.flatMap((g) => steps.map((b) => `#${r}${g}${b}`)));
  for (const color of [...DRAWN, ...HARD, ...sweep])
    for (const scheme of SCHEMES) {
      const t = theme(color, scheme);
      // links on native and the "New" badge draw the agency's colour itself as text
      for (const text of ['color.brand.primary', 'color.brand.text', 'color.link', 'color.brand.secondary'])
        for (const ground of ['color.surface.base', 'color.surface.raised']) {
          const ratio = contrast(t[text], t[ground]);
          assert.ok(ratio >= 4.5, `THE AGENCY COLOUR READS AS TEXT: ${color} ${scheme} ${text} on ${ground} ${ratio.toFixed(2)}`);
        }
    }
});

test('the look names its sizes and ships its font, also behind the agency\'s own', () => {
  const l = layersOf(resolver, { look: 'modern' });
  assert.deepEqual(sizesOf(l.overlay, l.pack), ['compact', 'medium', 'expanded', 'large', 'xlarge']);
  const fonts = fontsOf(resolver, { look: 'modern' });
  const register = readFileSync(join(SPIKE, '../../docs/licences.md'), 'utf8');
  for (const f of fonts) {
    for (const file of [f.src, f.licence]) assert.ok(existsSync(join(FIXTURES, 'core', 'fonts', file)), file);
    const hash = createHash('sha256').update(readFileSync(join(FIXTURES, 'core', 'fonts', f.src))).digest('hex');
    assert.ok(register.includes(`${f.src}`) && register.includes(hash), `A FONT WITHOUT ITS ROW IN THE LICENCE REGISTER: ${f.src} ${hash}`);
  }
  assert.match(fontFaceCss(fonts), /"Schibsted Grotesk".*font-weight: 400 900/);
  assert.deepEqual(fontsOf(resolver, { look: 'modern', brand: { font: 'Brnad Sans' } }), fonts, 'A FONT NAME WITH NO FILE FALLS BACK TO THE LOOK\'S FONT');
  assert.deepEqual(fontsOf(resolver, { set: {} }), []);
});

test('each size class of the look is drawn: its file, its place in the screen doc, its own contrast check', () => {
  const [wide, phone] = [theme('#0f766e'), theme('#0f766e', 'light', {}, undefined, 'compact')];
  assert.deepEqual([wide['sheet.radius'], wide['sheet.margin'], phone['sheet.radius'], phone['sheet.margin'], phone['font.size.title']], ['20px', '12px', '0px', '0px', '34px'], 'ON A PHONE THE SHEET RUNS TO THE EDGES');
  const f = loadTenant('oakridge-tutoring');
  const { bundle } = buildBundle(core, { ...f, theme: { ...f.theme, look: 'modern', brand: { color: '#0f766e' } } } as any);
  const { doc } = compileScreen(bundle, { roles: ['manager'], size: 'compact', client: core.clients.find((c) => c.id === 'web-1')!, locale: 'en', route: 'page.learners' });
  assert.deepEqual((doc as any).theme.sizes, ['compact', 'medium', 'expanded', 'large', 'xlarge'], 'THE SCREEN DOC NAMES THE LOOK\'S SIZES');
  const pale = structuredClone(resolver);
  pale.looks.modern.sizes.compact['color.text.muted'] = '#eeeeee';
  assert.ok(validateTheme(tokens, pale, { look: 'modern' }).length > 0, 'A SIZE OF THE LOOK IS CHECKED FOR CONTRAST');
});

test('high contrast keeps a line around everything the look draws without one', () => {
  const t = theme('#0f766e', 'high-contrast');
  for (const k of ['panel.border', 'tile.border', 'pill.border', 'button.border', 'iconButton.border', 'field.border'])
    assert.ok(contrast(t[k], t['color.surface.base']) >= 3, `HIGH CONTRAST DRAWS EVERY EDGE: ${k} ${t[k]}`);
});

test('the build writes the look\'s files: a theme per size and its font', () => {
  const tenants = mkdtempSync(join(tmpdir(), 'look-'));
  const out = join(SPIKE, 'out', `test-look-${process.pid}`);
  try {
    cpSync(join(FIXTURES, 'tenants', 'oakridge-tutoring'), join(tenants, 'oakridge-tutoring'), { recursive: true });
    const file = join(tenants, 'oakridge-tutoring', 'theme.overlay.yaml');
    writeFileSync(file, `${readFileSync(file, 'utf8')}\nlook: modern\nbrand: { color: "#0f766e" }\n`);
    const r = spawnSync('npx', ['tsx', 'compiler/src/cli.ts', '--tenants', tenants, '--out', out], { cwd: SPIKE, encoding: 'utf8' });
    assert.equal(r.status, 0, r.stderr.slice(-600));
    const at = (f: string) => join(out, 'theme', 'oakridge-tutoring', f);
    assert.ok(existsSync(at('light-comfortable-compact.json')), 'THE BUILD WRITES A FILE PER SIZE OF THE LOOK');
    assert.equal(JSON.parse(readFileSync(at('light-comfortable-compact.json'), 'utf8'))['sheet.margin'], '0px');
    assert.match(readFileSync(at('brand-fonts.css'), 'utf8'), /Schibsted Grotesk/, 'THE BUILD SHIPS THE LOOK\'S FONT');
    const [font] = fontsOf(resolver, { look: 'modern' });
    for (const f of [font.src, font.licence]) assert.ok(existsSync(join(out, 'brand', 'oakridge-tutoring', f)), `THE FONT AND ITS LICENCE TRAVEL TOGETHER: ${f}`);
  } finally {
    rmSync(out, { recursive: true, force: true });
    rmSync(tenants, { recursive: true, force: true });
  }
});

test('the console\'s theme page shows the look\'s colours and does not offer to change one it would not draw', () => {
  const agency = { look: 'modern', brand: { color: '#0f766e' }, set: { 'ref.color.primary.600': '#ff0000' } };
  assert.equal(swatch({}, agency, 'light', 'color.brand.primary').hex, '#0f766e', 'THE CONSOLE SHOWS THE COLOUR DRAWN');
  assert.deepEqual([readsValues({}, agency), readsValues({ look: 'modern' }, {}), readsValues({ look: 'modern' }, { look: 'classic' }), readsValues({}, {})], [false, false, true, true], 'A COLOUR THE LOOK DOES NOT READ IS NOT OFFERED');
});
