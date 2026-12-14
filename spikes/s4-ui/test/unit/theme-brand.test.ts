// The brand (G-THEME-6-7-3): logo slots per scheme, the favicon and web fonts from a theme overlay's `assets` (copied
// by the build, read by the web shell from `theme/<tenant>/brand.json`), and a gradient for the side panel. All
// optional: a tenant without assets gets no logo, favicon or fonts, and the gradient's two stops default to the side
// panel's flat fill, so it looks as before.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, symlinkSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { brandFiles, brandFor, compileTheme, contrastPairs, copyBrandFiles, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { ThemeOverlay } from '@s4/schema';
import { fontFaceCss, logoFor } from '../../web/src/shell/brand.ts';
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
