// The brand (G-THEME-6-7-3): logo slots per scheme, the favicon and web fonts from a theme overlay's `assets` (copied
// by the build, read by the web shell from `theme/<tenant>/brand.json`), and a gradient for the side panel. All
// optional: a tenant without assets gets no logo, favicon or fonts, and the gradient's two stops default to the side
// panel's flat fill, so it looks as before.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cpSync, mkdtempSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync, existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { brandFiles, brandFor, compileTheme, contrastPairs, copyBrandFiles, fontFaceCss, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { ThemeOverlay } from '@s4/schema';
import { logoFor } from '../../web/src/shell/brand.ts';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const overlay = (assets: unknown) => ({ format: 'ui/1', set: {}, defaults: { scheme: 'light', density: 'comfortable' }, assets });

test('assets: logo slots per scheme, a favicon, web fonts with a plain family name and a font file', () => {
  assert.ok(ThemeOverlay.safeParse(overlay({ logo: { full: { light: 'a/l.svg', dark: 'a/d.svg' }, mark: 'a/m.svg' }, favicon: 'a/f.svg', fonts: [{ family: 'Brand Sans', src: 'fonts/brand.woff2', weight: 600 }] })).success);
  for (const bad of [
    { fonts: [{ family: 'Brand"; } body { x', src: 'f.woff2' }] },
    { fonts: [{ family: 'Brand', src: 'f.svg' }] },
    { fonts: [{ family: 'Brand', src: '../f.woff2' }] },
    { favicon: '/etc/f.svg' },
    { fonts: [{ family: 'Brand', src: 'f.woff2', weight: 950 }] },
  ])
    assert.ok(!ThemeOverlay.safeParse(overlay(bad)).success, JSON.stringify(bad));
});

test('the brand of a scheme: its own file, else the light one; files under the tenant base; none without assets', () => {
  const a = { logo: { full: { light: 'l.svg', dark: 'd.svg' }, mark: 'm.svg' }, favicon: 'f.svg', fonts: [{ family: 'Brand Sans', src: 'b.woff2' }] };
  assert.deepEqual(brandFor(a, 'dark', 'brand/t/'), { logo: { full: 'brand/t/d.svg', mark: 'brand/t/m.svg' }, favicon: 'brand/t/f.svg', fonts: [{ family: 'Brand Sans', src: 'brand/t/b.woff2' }] });
  assert.equal(brandFor(a, 'high-contrast', 'brand/t/').logo.full, 'brand/t/l.svg');
  assert.deepEqual(brandFor(undefined, 'light', 'brand/t/'), { logo: {}, fonts: [] });
  assert.deepEqual(brandFiles(a).sort(), ['b.woff2', 'd.svg', 'f.svg', 'l.svg', 'm.svg']);
});

test('row k-call-controls: the call background pictures by name, pictures only; brand.json names their files', () => {
  assert.ok(ThemeOverlay.safeParse(overlay({ backgrounds: { classroom: 'a/class.png', 'study-2': 'a/s.jpg', hall: 'a/h.webp' } })).success);
  for (const bad of [
    { backgrounds: { classroom: 'a/class.svg' } },
    { backgrounds: { classroom: '../class.png' } },
    { backgrounds: { 'Class Room': 'a/c.png' } },
    { backgrounds: Object.fromEntries(Array.from({ length: 13 }, (_, i) => [`p${i}`, `a/${i}.png`])) },
  ])
    assert.ok(!ThemeOverlay.safeParse(overlay(bad)).success, JSON.stringify(bad));
  const a = { backgrounds: { classroom: 'a/class.png' } };
  assert.deepEqual(brandFor(a, 'dark', 'brand/t/'), { logo: {}, fonts: [], backgrounds: { classroom: 'brand/t/a/class.png' } });
  assert.deepEqual(brandFiles(a), ['a/class.png'], 'A BACKGROUND PICTURE IS NOT COPIED');
  assert.deepEqual(brandFor({ backgrounds: {} }, 'light', 'brand/t/'), { logo: {}, fonts: [] });
});

test('G-THEME-32: a brand with fonts names their stylesheet; one without fonts names none', () => {
  const css = 'theme/t/brand-fonts.css';
  assert.equal(brandFor({ fonts: [{ family: 'Brand Sans', src: 'b.woff2' }] }, 'dark', 'brand/t/', css).fontsCss, css);
  assert.equal(brandFor({ favicon: 'f.svg' }, 'light', 'brand/t/', css).fontsCss, undefined);
  assert.equal(brandFor(undefined, 'light', 'brand/t/', css).fontsCss, undefined);
});

test('G-THEME-32: the build writes the fonts\' @font-face rules to a stylesheet the shell links, its URLs relative to it', () => {
  const t = mkdtempSync(join(tmpdir(), 'brand-css-'));
  const tenants = join(t, 'tenants');
  cpSync(join(SPIKE, 'fixtures', 'tenants', 'northwind-care'), join(tenants, 'northwind-care'), { recursive: true });
  const ov = join(tenants, 'northwind-care', 'theme.overlay.yaml');
  writeFileSync(ov, readFileSync(ov, 'utf8').replace('  favicon: assets/favicon.svg', '  favicon: assets/favicon.svg\n  fonts: [{ family: Brand Sans, src: fonts/brand.woff2, weight: 600 }]'));
  mkdirSync(join(tenants, 'northwind-care', 'fonts'));
  writeFileSync(join(tenants, 'northwind-care', 'fonts', 'brand.woff2'), 'wOF2');
  const out = join(SPIKE, 'out', `test-brand-css-${process.pid}`); // a build that is not --product writes under out/
  const r = spawnSync('npx', ['tsx', 'compiler/src/cli.ts', '--tenants', tenants, '--tenant', 'northwind-care', '--out', out], { cwd: SPIKE, encoding: 'utf8' });
  try {
    assert.equal(r.status, 0, r.stderr.slice(-600));
    const brand = JSON.parse(readFileSync(join(out, 'theme', 'northwind-care', 'brand.json'), 'utf8'));
    for (const s of SCHEMES) assert.equal(brand[s].fontsCss, 'theme/northwind-care/brand-fonts.css', s);
    assert.equal(
      readFileSync(join(out, 'theme', 'northwind-care', 'brand-fonts.css'), 'utf8'),
      '@font-face { font-family: "Brand Sans"; src: url("../../brand/northwind-care/fonts/brand.woff2") format("woff2"); font-weight: 600; font-style: normal; font-display: swap; }\n',
    );
    assert.equal(readFileSync(join(out, 'brand', 'northwind-care', 'fonts', 'brand.woff2'), 'utf8'), 'wOF2', 'the url resolves to the copied font');
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
});

test('the build copies the brand files and refuses one that is missing or resolves outside the tenant directory', () => {
  const t = mkdtempSync(join(tmpdir(), 'brand-'));
  const dir = join(t, 'tenant');
  mkdirSync(join(dir, 'a'), { recursive: true });
  writeFileSync(join(dir, 'a', 'l.svg'), '<svg/>');
  writeFileSync(join(t, 'secret.txt'), 'x');
  symlinkSync(join(t, 'secret.txt'), join(dir, 'a', 'out.svg'));
  const out = join(t, 'out');
  assert.deepEqual(copyBrandFiles({ logo: { full: 'a/l.svg' } }, dir, out), []);
  assert.equal(readFileSync(join(out, 'a', 'l.svg'), 'utf8'), '<svg/>');
  const bad = copyBrandFiles({ logo: { full: 'a/out.svg', mark: 'a/none.svg' } }, dir, join(t, 'out2'));
  assert.deepEqual(bad, ['a/out.svg: not a file inside the tenant directory', 'a/none.svg: no such file']);
  assert.ok(!existsSync(join(t, 'out2', 'a', 'out.svg')), 'nothing copied for a refused file');
});

test('the web shell: the full logo heads a sidebar, the mark a rail, none on bottom tabs; one @font-face per font', () => {
  const b = { logo: { full: 'f.svg', mark: 'm.svg' }, fonts: [] };
  assert.equal(logoFor(b, 'sidebar'), 'f.svg');
  assert.equal(logoFor(b, 'rail'), 'm.svg');
  assert.equal(logoFor(b, 'bottom-tabs'), undefined);
  assert.equal(logoFor(null, 'sidebar'), undefined);
  assert.equal(
    fontFaceCss([{ family: 'Brand Sans', src: 'brand/t/b.woff2', weight: 600 }, { family: 'x"; }', src: 'brand/t/x.woff2' }]),
    '@font-face { font-family: "Brand Sans"; src: url("brand/t/b.woff2") format("woff2"); font-weight: 600; font-style: normal; font-display: swap; }',
  );
});

test('side panel gradient: both stops default to its flat fill, for every tenant and scheme; text is checked on each stop', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      for (const k of ['sidebar.background.start', 'sidebar.background.end']) if (t[k] !== t['color.surface.raised']) diff.push(`${name} ${scheme} ${k}=${t[k]}`);
    }
  }
  assert.deepEqual(diff, []);
  const pairs = contrastPairs(core.tokens).map(([f, b]) => `${f}/${b}`);
  for (const p of ['color.text.default/sidebar.background.start', 'color.text.default/sidebar.background.end', 'color.text.muted/sidebar.background.end']) assert.ok(pairs.includes(p), p);
  const set = { 'sidebar.background.start': '{color.brand.soft}', 'sidebar.background.end': '{color.surface.base}' };
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }, undefined), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'sidebar.background.end': '#475467' } }).map((e) => `${e.code}:${e.params.pair}`);
  assert.ok(codes.includes('ui.theme.contrast_low:color.text.default/sidebar.background.end'), codes.join(' '));
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  assert.match(css, /^\.nav-sidebar, \.nav-rail \{ background-image: linear-gradient\(var\(--sidebar-background-start\), var\(--sidebar-background-end\)\); \}$/m);
});

test('G-THEME-3: highlight tiles and the logo tile take a gradient; each stop defaults to what they drew, text is checked on both', () => {
  const WAS: Record<string, string> = {
    'tile.background.start': 'color.surface.raised',
    'tile.background.end': 'color.surface.raised',
    'sidebar.logo.background.start': 'color.surface.clear',
    'sidebar.logo.background.end': 'color.surface.clear',
    'sidebar.logo.radius': 'radius.none',
    'sidebar.logo.padding': 'space.0',
  };
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      for (const [k, was] of Object.entries(WAS)) if (t[k] !== t[was]) diff.push(`${name} ${scheme} ${k}=${t[k]} was ${was}=${t[was]}`);
    }
  }
  assert.deepEqual(diff, []);
  const pairs = contrastPairs(core.tokens).map(([f, b]) => `${f}/${b}`);
  for (const fg of ['tile.value.text', 'tile.label.text']) for (const bg of ['tile.background.start', 'tile.background.end']) assert.ok(pairs.includes(`${fg}/${bg}`), `${fg}/${bg}`);
  const set = { 'tile.background.start': '{color.brand.soft}', 'tile.background.end': '{color.surface.raised}', 'sidebar.logo.background.start': '{color.brand.primary}', 'sidebar.logo.background.end': '{color.brand.soft}', 'sidebar.logo.radius': '{radius.lg}', 'sidebar.logo.padding': '{space.2}' };
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'tile.background.end': '#475467' } }).map((e) => `${e.code}:${e.params.pair}`);
  assert.ok(codes.includes('ui.theme.contrast_low:tile.value.text/tile.background.end'), codes.join(' '));
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  assert.match(css, /^\.tile \{[^}]*background-image: linear-gradient\(var\(--tile-background-start\), var\(--tile-background-end\)\);/m);
  assert.match(css, /^\.brand-logo img \{[^}]*background-image: linear-gradient\(var\(--sidebar-logo-background-start\), var\(--sidebar-logo-background-end\)\); border-radius: var\(--sidebar-logo-radius\); padding: var\(--sidebar-logo-padding\);/m);
});
