// Tile tokens (lane KG-PPL, G-THEME-26): a stat tile reads `tile.{radius,padding,shadow}`, its value
// `tile.value.{size,tracking}` and places its icon by `tile.icon.placement` (`start`, or `top-end`: the top right
// corner). Each defaults to what the tile rendered before, in every tenant, scheme and density, so a tenant that sets
// none renders as before; a pack or tenant overlay sets them like any other token.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);
const TILE_WAS: Record<string, string> = {
  'tile.radius': 'radius.card',
  'tile.padding': 'space.4',
  'tile.shadow': 'shadow.raised',
  'tile.value.size': 'font.size.display',
  'tile.value.tracking': 'font.tracking.normal',
  // the value inherited the body family; it reads the accent family, which no tenant sets yet (G-THEME-8)
  'tile.value.family': 'font.family.body',
};

test('tile tokens default to what the tile read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(TILE_WAS)) if (t[tok] !== t[was]) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${t[was]}`);
        if (t['tile.icon.placement'] !== 'start') diff.push(`${name} ${scheme} ${density} tile.icon.placement=${t['tile.icon.placement']}`);
      }
  }
  assert.deepEqual(diff, []);
});

test('tile padding follows density like the space token it aliases', () => {
  const at = (density: string) => compileTheme(core.tokens, core.resolver, { set: {} }, 'light', density);
  assert.deepEqual(DENSITIES.map((d) => at(d)['tile.padding']), DENSITIES.map((d) => at(d)['space.4']));
});

test('a tenant overlay sets the tile tokens; an unknown tile token or icon placement is refused', () => {
  const set = { 'tile.radius': '{radius.lg}', 'tile.padding': '{space.5}', 'tile.shadow': '{shadow.overlay}', 'tile.value.size': '32px', 'tile.value.tracking': '-0.02em', 'tile.icon.placement': 'top-end' };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(['tile.radius', 'tile.padding', 'tile.value.size', 'tile.value.tracking', 'tile.icon.placement'].map((k) => t[k]), ['12px', '20px', '32px', '-0.02em', 'top-end']);
  assert.equal(t['tile.shadow'], t['shadow.overlay']);
  assert.equal(compileTheme(core.tokens, core.resolver, { set: { 'icons.placement': 'top-end' } }, 'light', 'comfortable')['tile.icon.placement'], 'top-end', 'tile.icon.placement aliases icons.placement');
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }), []);
  const codes = (o: any) => validateTheme(core.tokens, core.resolver, o).map((e) => `${e.code}:${e.params.token ?? e.params.placement}`);
  assert.ok(codes({ set: { 'tile.gap': '4px' } }).includes('ui.theme.unknown_token:tile.gap'));
  assert.ok(codes({ set: { 'tile.icon.placement': 'middle' } }).includes('ui.theme.unknown_icon_placement:middle'), 'a placement no renderer draws');
  assert.ok(codes({ set: {}, schemes: { dark: { 'tile.icon.placement': 'left' } } }).includes('ui.theme.unknown_icon_placement:left'), 'also in a scheme\'s values');
  assert.ok(codes({ set: { 'icons.placement': 'middle' } }).includes('ui.theme.unknown_icon_placement:middle'), 'the system token tile.icon.placement aliases is checked too');
});

test('a tile reads the tile tokens in the web renderer', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  // every declaration of every rule with exactly this selector
  const decls = (selector: string) => {
    const out: string[] = [];
    for (let at = css.indexOf(`\n${selector} {`); at >= 0; at = css.indexOf(`\n${selector} {`, at + 1)) out.push(...css.slice(at + selector.length + 3, css.indexOf('}', at)).split(';').map((d) => d.trim()));
    assert.ok(out.length > 0, `rule ${selector}`);
    return out;
  };
  const tile = decls('.tile');
  for (const d of ['border-radius: var(--tile-radius)', 'padding: var(--tile-padding)', 'box-shadow: var(--tile-shadow)']) assert.ok(tile.includes(d), `.tile sets ${d}`);
  const value = decls('.tile-value');
  assert.ok(value.includes('font-size: var(--tile-value-size)') && value.includes('letter-spacing: var(--tile-value-tracking)'), 'the value reads tile.value.size and tracking');
  assert.ok(decls(".tile[data-icon-placement='top-end'] svg.icon").includes('position: absolute'), 'top-end takes the icon out of the flow, into the corner');
  for (const f of ['registry.tsx', 'records-blocks.tsx']) assert.ok(readFileSync(join(SPIKE, 'web', 'src', f), 'utf8').includes("data-icon-placement={ctx.theme['tile.icon.placement']}"), `${f}: the tile carries its icon placement`);
});

test('G-THEME-8: font.family.accent defaults to the heading family; set, it draws the tile value and nothing else', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) {
      const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme);
      assert.equal(t['font.family.accent'], t['font.family.heading'], `${name} ${scheme}`);
    }
  }
  const set = { 'font.family.accent': ['Fraunces', 'Georgia', 'serif'] };
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }), []);
  const was = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable');
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.match(t['tile.value.family'], /^Fraunces, Georgia, serif$/);
  const changed = Object.keys(t).filter((k) => t[k] !== was[k]).sort();
  assert.deepEqual(changed, ['font.family.accent', 'tile.value.family']);
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  assert.match(css, /\n\.tile-value \{[^}]*font-family: var\(--tile-value-family\)/, 'the web tile value reads tile.value.family');
});

test('G-THEME-8: the native tiles draw their value in tile.value.family', async () => {
  const { createElement: h } = await import('react');
  const { html, recordsCtx } = await import('./native-render.ts');
  const { ThemeCtx } = await import('../../native/src/registry.tsx');
  const { TileView } = await import('../../native/src/blocks/records/tile.tsx');
  const node = { type: 'tile@1', id: 't', props: { value: 'n', label: 'Learners' } };
  const data = { res: { rows: [{ n: 12 }] }, loading: false, error: null } as any;
  const draw = (theme: Record<string, string>) => html(h(ThemeCtx.Provider, { value: theme }, h(TileView, { node, ctx: recordsCtx(), data })));
  assert.match(draw({ 'font.family.body': 'Inter', 'tile.value.family': 'Fraunces' }), /font-family:Fraunces[^>]*>12</);
  assert.match(draw({ 'font.family.body': 'Inter' }), /font-family:Inter[^>]*>12</, 'no tile token: the body family as before');
  const registry = readFileSync(join(SPIKE, 'native', 'src', 'registry.tsx'), 'utf8');
  assert.ok(registry.includes("fontWeight: '700', fontFamily: th.figure"), 'the mock-API tile reads it too');
});

test('G-PCL-9: tile.label.placement defaults to after in every tenant; before is accepted, another value refused', () => {
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES) assert.equal(compileTheme(core.tokens, core.resolver, f.theme, scheme, 'comfortable', f.packTheme)['tile.label.placement'], 'after', `${name} ${scheme}`);
  }
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set: { 'tile.label.placement': 'before' } }), []);
  const codes = (o: any) => validateTheme(core.tokens, core.resolver, o).map((e) => `${e.code}:${e.params.token}=${e.params.value}@${e.params.source}`);
  assert.deepEqual(codes({ set: { 'tile.label.placement': 'above' } }), ['ui.theme.unknown_choice:tile.label.placement=above@tenant']);
  assert.deepEqual(codes({ set: {}, schemes: { dark: { 'tile.label.placement': 'top' } } }), ['ui.theme.unknown_choice:tile.label.placement=top@tenant:dark']);
  assert.deepEqual(codes({ set: {}, sizes: { compact: { 'tile.label.placement': 'x' } } }), ['ui.theme.unknown_choice:tile.label.placement=x@tenant:compact']);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set: {} }, { set: { 'tile.label.placement': 'under' } }).map((e) => e.code), ['ui.theme.unknown_choice'], 'a pack value too');
});

test('G-PCL-9: the native tile draws its label above the value with tile.label.placement before', async () => {
  const { createElement: h } = await import('react');
  const { html, recordsCtx } = await import('./native-render.ts');
  const { ThemeCtx } = await import('../../native/src/registry.tsx');
  const { TileView } = await import('../../native/src/blocks/records/tile.tsx');
  const node = { type: 'tile@1', id: 't', props: { value: 'n', label: 'Learners' } };
  const data = { res: { rows: [{ n: 12 }] }, loading: false, error: null } as any;
  const draw = (theme: Record<string, string>) => html(h(ThemeCtx.Provider, { value: theme }, h(TileView, { node, ctx: recordsCtx(), data })));
  const order = (s: string) => s.indexOf('>Learners<') < s.indexOf('>12<') ? 'label first' : 'value first';
  assert.equal(order(draw({ 'tile.label.placement': 'before' })), 'label first');
  assert.equal(order(draw({ 'tile.label.placement': 'after' })), 'value first');
  assert.equal(order(draw({})), 'value first', 'no token: as before');
});

test('G-PCL-9: the native mock-API tile (a repeat item or a page source) draws its label above the value with before', async () => {
  const { createElement: h } = await import('react');
  const { html, recordsCtx } = await import('./native-render.ts');
  const { ThemeCtx, Tile } = await import('../../native/src/registry.tsx');
  const node = { type: 'block', block: 'tile@1', id: 't', props: { value: 'n', label: 'Unfilled slots' } };
  const ctx = recordsCtx({ api: { kind: 'mock' }, scope: { item: { n: 5 } } });
  const draw = (theme: Record<string, string>) => html(h(ThemeCtx.Provider, { value: theme }, h(Tile, { node, ctx })));
  const order = (s: string) => (s.indexOf('>Unfilled slots<') < s.indexOf('>5<') ? 'label first' : 'value first');
  assert.equal(order(draw({ 'tile.label.placement': 'before' })), 'label first');
  assert.equal(order(draw({ 'tile.label.placement': 'after' })), 'value first');
  assert.equal(order(draw({})), 'value first', 'no token: as before');
});
