// G-RESP-3: when a filter panel is a sheet, and its presentation prop.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { BLOCK_PROPS } from '@s4/schema';
import { asSheet, SHEET_BELOW } from '../../web/src/blocks/filter-sheet/logic.ts';

test('G-RESP-3: auto is a sheet below 768 px; inline and sheet hold at every width', () => {
  assert.equal(SHEET_BELOW, 768);
  assert.equal(asSheet(undefined, 375), true, 'G-RESP-3: SHEET BELOW 768 by default');
  assert.equal(asSheet('auto', 767), true, 'G-RESP-3: SHEET BELOW 768');
  assert.equal(asSheet('auto', 768), false, 'G-RESP-3: INLINE FROM 768');
  assert.equal(asSheet('auto', 1440), false);
  assert.equal(asSheet('inline', 375), false);
  assert.equal(asSheet('sheet', 1440), true);
});

test('G-RESP-3: presentation is one of auto, inline, sheet; the catalogue cases are valid', () => {
  const base = { targets: ['list'], fields: [{ field: 'level', kind: 'chips' }] };
  const ok = (p: unknown) => BLOCK_PROPS['filter-panel@1'].safeParse(p).success;
  for (const v of ['auto', 'inline', 'sheet']) assert.ok(ok({ ...base, presentation: v }), v);
  assert.equal(ok({ ...base, presentation: 'drawer' }), false);
  const cases = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/blocks/filter-panel/examples.yaml'), 'utf8')).cases;
  const sheet = cases.find((c: any) => c.id === 'phone-sheet');
  assert.ok(sheet && ok(sheet.node.props), 'the phone-sheet case is valid props');
});
