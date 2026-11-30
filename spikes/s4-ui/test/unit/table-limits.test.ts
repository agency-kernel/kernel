// Table limits (block B2): a table takes up to 24 columns and 8 row actions; beyond the inline ones (3 by default)
// the actions go into an overflow menu, never a menu of one; the `rank` format shows a position (#1) and anything
// else as plain text.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS, ROW_ACTIONS_INLINE, TABLE_MAX_COLUMNS, TABLE_MAX_ROW_ACTIONS } from '@s4/schema';
import { FORMAT_NAMES, formatValue, isKnown } from '@s4/runtime';
import { menuMove, splitActions } from '../../web/src/blocks/table-limits/overflow.ts';

test('a table takes up to 24 columns and 8 row actions', () => {
  const s = BLOCK_PROPS['table@2'];
  const t = (cols: number, acts: number, extra: object = {}) => ({
    query: 'q.list',
    columns: Array.from({ length: cols }, (_, i) => `c${i}`),
    row_actions: Array.from({ length: acts }, (_, i) => ({ command: `e.c${'abcdefghij'[i]}` })),
    ...extra,
  });
  assert.equal(TABLE_MAX_COLUMNS, 24);
  assert.equal(TABLE_MAX_ROW_ACTIONS, 8);
  assert.ok(s.safeParse(t(24, 8)).success);
  assert.ok(!s.safeParse(t(25, 0)).success);
  assert.ok(!s.safeParse(t(1, 9)).success);
  assert.ok(s.safeParse(t(1, 8, { row_actions_inline: 0 })).success);
  assert.ok(!s.safeParse(t(1, 8, { row_actions_inline: 9 })).success);
});

test('row actions beyond the inline ones go into the menu; never a menu of one', () => {
  const a = (n: number) => Array.from({ length: n }, (_, i) => i);
  assert.equal(ROW_ACTIONS_INLINE, 3);
  assert.deepEqual(splitActions(a(3), undefined), { inline: [0, 1, 2], more: [] });
  assert.deepEqual(splitActions(a(4), undefined), { inline: [0, 1, 2, 3], more: [] }, 'one left over: inline');
  assert.deepEqual(splitActions(a(5), undefined), { inline: [0, 1, 2], more: [3, 4] });
  assert.deepEqual(splitActions(a(8), 0), { inline: [], more: [0, 1, 2, 3, 4, 5, 6, 7] });
  assert.deepEqual(splitActions(a(10), 8), { inline: a(8), more: [] }, 'never more than 8');
  assert.deepEqual(splitActions(a(6), -1), { inline: [0, 1, 2], more: [3, 4, 5] }, 'a bad count is the default');
  assert.equal(menuMove(0, 'ArrowDown', 3), 1);
  assert.equal(menuMove(2, 'ArrowDown', 3), 0);
  assert.equal(menuMove(0, 'ArrowUp', 3), 2);
  assert.equal(menuMove(-1, 'ArrowDown', 3), 0);
  assert.equal(menuMove(1, 'End', 3), 2);
  assert.equal(menuMove(1, 'x', 3), null);
});

test('rank: a registry format showing a position; anything else plain', () => {
  assert.ok((FORMAT_NAMES as readonly string[]).includes('rank'));
  assert.ok(isKnown('format', 'rank'));
  assert.equal(formatValue(1, 'rank', 'en', {}), '#1');
  assert.equal(formatValue('12', 'rank', 'fr', {}), '#12');
  assert.equal(formatValue(0, 'rank', 'en', {}), '0');
  assert.equal(formatValue(2.5, 'rank', 'en', {}), '2.5');
  assert.equal(formatValue('n/a', 'rank', 'en', {}), 'n/a');
});
