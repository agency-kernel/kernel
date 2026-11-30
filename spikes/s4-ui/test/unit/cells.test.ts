// Table cells (Phase 1): a column's optional icon and second line are valid props, kept in the compiled document,
// and the catalogue cases parse.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');

test('every cell catalogue case is valid table@2 props; cell props stay closed', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/blocks/table/examples.yaml'), 'utf8')).cases;
  for (const c of cases) assert.ok(BLOCK_PROPS['table@2'].safeParse(c.node.props).success, c.id);
  assert.equal(BLOCK_PROPS['table@2'].safeParse({ query: 'q.x', columns: [{ field: 'a', colour: 'red' }] }).success, false);
});

test('a column\'s icon and second line reach the compiled document', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('brightpath', (f: any) => {
    const walk = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map(walk).find(Boolean));
    const t = walk(f.pages['page.invoices'].layout);
    t.props.columns = [{ field: 'payer', secondary: 'number', icon: 'receipt' }, 'amount'];
  });
  assert.deepEqual(errors, []);
  const doc: any = compileScreen(bundle, { roles: ['finance'], size: 'expanded', client: web, locale: 'en', route: 'page.invoices' }).doc;
  const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map(find).find(Boolean));
  assert.deepEqual(find(doc.root).props.columns[0], { field: 'payer', secondary: 'number', icon: 'receipt' });
});
