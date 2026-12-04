// Tiles (Phase 1): icon, tone and caption are valid optional props, reach the compiled document (the caption
// localised), and the catalogue cases parse. A threshold that holds wins over the tile's own tone.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');

test('every tile catalogue case is valid tile@1 props; tile props stay closed', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/tile/examples.yaml'), 'utf8')).cases;
  assert.ok(cases.length >= 4);
  for (const c of cases) assert.ok(BLOCK_PROPS['tile@1'].safeParse(c.node.props).success, c.id);
  assert.equal(BLOCK_PROPS['tile@1'].safeParse({ label: 'x', value: 'v', colour: 'red' }).success, false);
});

test('a tile\'s icon, tone and localised caption reach the compiled document', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('brightpath', (f: any) => {
    const find = (n: any): any => (n?.id === 'fin_tile' ? n : [...(n?.children ?? []), ...(n?.template ? [n.template] : [])].map(find).find(Boolean));
    Object.assign(find(f.pages['page.invoices'].layout).props, { icon: 'chart', tone: 'brand', caption: { t: 'title.invoices' } });
  });
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['finance'], size: 'expanded', client: web, locale: 'en', route: 'page.invoices' }).doc;
  const find = (n: any): any => (n?.id === 'fin_tile' ? n : [...(n?.children ?? []), ...(n?.template ? [n.template] : [])].map(find).find(Boolean));
  const t = find(doc.root);
  assert.equal(t.props.icon, 'chart');
  assert.equal(t.props.tone, 'brand');
  assert.equal(typeof t.props.caption, 'string');
  assert.notEqual(t.props.caption, 'title.invoices', 'the caption is localised');
});

test('a tile\'s hint (G20) is an optional label prop, localised in the compiled document', () => {
  assert.ok(BLOCK_PROPS['tile@1'].safeParse({ label: 'x', value: 'v', hint: 'Why this number' }).success);
  assert.ok(BLOCK_PROPS['tile@1'].safeParse({ label: 'x', value: 'v', hint: { t: 'title.invoices' } }).success);
  assert.equal(BLOCK_PROPS['tile@1'].safeParse({ label: 'x', value: 'v', hint: 3 }).success, false);
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const find = (n: any): any => (n?.id === 'fin_tile' ? n : [...(n?.children ?? []), ...(n?.template ? [n.template] : [])].map(find).find(Boolean));
  const { bundle, errors } = bundleFor('brightpath', (f: any) => {
    Object.assign(find(f.pages['page.invoices'].layout).props, { hint: { t: 'title.invoices' } });
  });
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['finance'], size: 'expanded', client: web, locale: 'en', route: 'page.invoices' }).doc;
  const t = find(doc.root);
  assert.equal(typeof t.props.hint, 'string');
  assert.notEqual(t.props.hint, 'title.invoices', 'the hint is localised');
});
