// G-UIK-2: row-detail props are bounded and closed; the examples are valid table@2 props.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { BLOCK_PROPS } from '@s4/schema';
import { DOWNGRADERS } from '@s4/compiler';
import { bundleFor } from './helpers.ts';

const ok = (p: unknown) => BLOCK_PROPS['table@2'].safeParse(p).success;

test('G-UIK-2: every row-detail example is valid table@2 props', () => {
  const cases = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/blocks/row-detail/examples.yaml'), 'utf8')).cases;
  for (const c of cases) assert.ok(ok(c.node.props), c.id);
});

test('G-UIK-2: sections need fields, columns are 1-4, unknown keys are refused', () => {
  const base = { query: 'q.x', columns: ['a'] };
  assert.ok(ok({ ...base, row_detail: { sections: [{ label: 'A', icon: 'user', columns: 4, fields: ['a'] }] } }));
  assert.equal(ok({ ...base, row_detail: { sections: [{ fields: [] }] } }), false);
  assert.equal(ok({ ...base, row_detail: { sections: [{ columns: 5, fields: ['a'] }] } }), false);
  assert.equal(ok({ ...base, row_detail: { sections: [{ fields: ['a'], query: 'q.y' }] } }), false);
});

/** Oakridge's learners list with these row-detail fields (q.learners.list returns no birth_date and no notes). */
const withDetail = (fields: string[]) =>
  bundleFor('oakridge-tutoring', (f: any) => {
    const find = (n: any): any => (Array.isArray(n) ? n.map(find).find(Boolean) : n && typeof n === 'object' ? (n.id === 'list' ? n : Object.values(n).map(find).find(Boolean)) : undefined);
    find(f.pages['page.learners']).props.row_detail = { sections: [{ label: 'Identity', fields }] };
  }).errors.filter((e) => e.code === 'ui.ref.unknown_field');

test('G-UIK-2: row-detail fields must be fields the list query returns', () => {
  assert.deepEqual(withDetail(['first_name', 'email']), [], 'list fields compile');
  const bad = withDetail(['first_name', 'birth_date', 'no_such_field']).map((e) => e.params.field);
  assert.deepEqual(bad.sort(), ['birth_date', 'no_such_field'], `G-UIK-2: UNDECLARED DETAIL FIELD REFUSED: ${JSON.stringify(bad)}`);
});

test('G-UIK-2: the table@2 downgrader drops row_detail for an older client', () => {
  const down = DOWNGRADERS['table@2']({ query: 'q.x', columns: ['a'], row_detail: { sections: [{ fields: ['a'] }] } });
  assert.equal('row_detail' in down, false, 'G-UIK-2: DOWNGRADE DROPS ROW_DETAIL');
  assert.deepEqual(down.columns, ['a']);
});
