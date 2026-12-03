// Table tokens (lane KT): table cells and header labels read `table.cell.*` and `table.header.{size,weight}`, each
// defaulting to what the table rule read before, in every tenant, scheme and density, so a tenant that sets none
// renders as before; a pack or tenant overlay sets them like any other token.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);
const TABLE_WAS: Record<string, string> = {
  'table.cell.paddingX': 'space.2',
  'table.cell.paddingY': 'space.2',
  'table.header.size': 'font.size.small',
  'table.header.weight': 'font.weight.strong',
};

test('table tokens default to what the table rule read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(TABLE_WAS)) if (t[tok] !== t[was]) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${t[was]}`);
        // a dense table halves the vertical padding: what it read before was space.1
        if (`${parseFloat(t['table.cell.paddingY']) / 2}px` !== t['space.1']) diff.push(`${name} ${scheme} ${density} dense paddingY ${t['table.cell.paddingY']}/2 was space.1=${t['space.1']}`);
      }
  }
  assert.deepEqual(diff, []);
});

test('table cell padding follows density like the space token it aliases', () => {
  const at = (density: string) => compileTheme(core.tokens, core.resolver, { set: {} }, 'light', density);
  assert.deepEqual(DENSITIES.map((d) => at(d)['table.cell.paddingY']), DENSITIES.map((d) => at(d)['space.2']));
  assert.equal(at('compact')['table.cell.paddingX'], '6px', 'compact cell padding');
});

test('a tenant overlay sets the table tokens; an unknown table token is refused', () => {
  const set = { 'table.cell.paddingX': '{space.3}', 'table.cell.paddingY': '{space.1}', 'table.header.size': '{font.size.caption}', 'table.header.weight': '{font.weight.bold}' };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(Object.keys(TABLE_WAS).map((k) => t[k]), ['12px', '4px', '12px', '700']);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'table.cell.gap': '4px' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:table.cell.gap'), codes.join(' '));
});

test('table cells and header labels read the table tokens in the web renderer', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const decls = (selector: string) => {
    const at = css.indexOf(`${selector} {`);
    assert.ok(at >= 0, `rule ${selector}`);
    return css.slice(at + selector.length + 2, css.indexOf('}', at)).split(';').map((d) => d.trim());
  };
  assert.ok(decls('.tbl th, .tbl td').includes('padding: var(--table-cell-paddingY) var(--table-cell-paddingX)'), 'cell padding reads table.cell.*');
  assert.ok(decls('.dense .tbl th, .dense .tbl td').includes('padding: calc(var(--table-cell-paddingY) / 2) var(--table-cell-paddingX)'), 'dense cell padding reads table.cell.*');
  const th = decls('.tbl th');
  assert.ok(th.includes('font-size: var(--table-header-size)') && th.includes('font-weight: var(--table-header-weight)'), 'header label reads table.header.size and weight');
  // a sortable header's button takes the header's weight, not a fixed one
  assert.ok(!decls('.th-sort').some((d) => d.startsWith('font-weight')), 'th-sort sets no weight of its own');
});
