// Heading tokens (G-THEME-24): the page title's and the section headings' weight and letter spacing. Each defaults
// to what the heading rules read before them (bold title, strong sections, no extra spacing), so a tenant that sets
// none renders as before; a tenant or pack sets any of them by value, on the web and on native.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { headingType } from '../../native/src/heading-type.ts';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);

const WAS: Record<string, string> = {
  'heading.title.weight': 'font.weight.bold',
  'heading.title.tracking': 'font.tracking.normal',
  'heading.section.weight': 'font.weight.strong',
  'heading.section.tracking': 'font.tracking.normal',
};

test('heading tokens default to what the heading rules read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(WAS)) if (t[tok] !== t[was]) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${t[was]}`);
        if (t['heading.title.tracking'] !== '0em' || t['heading.section.tracking'] !== '0em') diff.push(`${name} ${scheme} ${density} tracking is not zero`);
      }
  }
  assert.deepEqual(diff, []);
});

test('a tenant overlay sets the page title and section heading weight and tracking; unknown names are refused', () => {
  const set = { 'heading.title.weight': '{font.weight.strong}', 'heading.title.tracking': '{font.tracking.tight}', 'heading.section.weight': '{font.weight.medium}', 'heading.section.tracking': '{font.tracking.wide}' };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(Object.keys(set).map((k) => t[k]), ['600', '-0.01em', '500', '0.06em']);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }, undefined), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'heading.title.size': '30px' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:heading.title.size'), codes.join(' '));
});

test('web page titles and section headings read the heading tokens', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const decls = (sel: string) => (new RegExp(`^${sel} \\{([^}]*)\\}`, 'm').exec(css)?.[1] ?? '').split(';').map((d) => d.trim());
  for (const d of ['font-weight: var(--heading-title-weight)', 'letter-spacing: var(--heading-title-tracking)']) assert.ok(decls('h1').includes(d), `h1 has ${d}`);
  for (const d of ['font-weight: var(--heading-section-weight)', 'letter-spacing: var(--heading-section-tracking)']) assert.ok(decls('h2').includes(d), `h2 has ${d}`);
});

test('native page titles and section headings read the heading tokens; tracking in em scales with the size', () => {
  const base = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  assert.deepEqual(headingType(base, 'title', 22), { fontWeight: '700', letterSpacing: 0 });
  assert.deepEqual(headingType(base, 'section', 17.6), { fontWeight: '600', letterSpacing: 0 });
  const t = compileTheme(core.tokens, core.resolver, { set: { 'heading.title.weight': '{font.weight.medium}', 'heading.title.tracking': '{font.tracking.tight}', 'heading.section.tracking': '1px' } }, 'light', 'comfortable');
  assert.deepEqual(headingType(t, 'title', 22), { fontWeight: '500', letterSpacing: -0.22 });
  assert.deepEqual(headingType(t, 'section', 17.6), { fontWeight: '600', letterSpacing: 1 });
  assert.match(readFileSync(join(SPIKE, 'native', 'src', 'NativeApp.tsx'), 'utf8'), /\.\.\.headingType\(theme, 'title'/);
  assert.match(readFileSync(join(SPIKE, 'native', 'src', 'registry.tsx'), 'utf8'), /\.\.\.headingType\(th\.t, 'section', size\)/);
});
