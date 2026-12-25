// G-PCW-23: filter-panel@1 draws a widget over a read-model column (a computed date, a count) with the column's own
// type, as it does over a stored field: the same kinds fit, the same served operators gate it, and the terms it
// builds carry that type (a date range's `to` is the day after).
process.env.TZ = 'Europe/Paris';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { EntityMeta } from '@s4/runtime';
import { fieldOf, filterOf, shown, wireType, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';

const meta = (read_model: EntityMeta['read_model'], operators: Record<string, string[]>): EntityMeta => ({
  entity: 'learner', label: 'Learner', states: [], commands: {},
  fields: [{ name: 'level', type: 'text', nullable: false, required: true, label: 'Level', rules: {}, options: [] }],
  list: { search: [], filter: [], sort: [], operators },
  read_model,
});
const NEXT = { name: 'next_lesson_on', kind: 'computed', type: 'date', label: 'Next lesson' };

test('G-PCW-23: A COMPUTED DATE IS A DATE FIELD OF THE PANEL', () => {
  const m = meta([NEXT], { next_lesson_on: ['range', 'relative'] });
  const f: PanelField = { field: 'next_lesson_on', kind: 'date_range' };
  const fm = shown(f, m);
  assert.equal(fm?.type, 'date');
  assert.equal(fm?.label, 'Next lesson');
  assert.ok(shown({ field: 'next_lesson_on', kind: 'presets' }, m), 'presets fit a computed date');
  const typeOf = (n: string) => wireType(fieldOf(m, n));
  assert.deepEqual(filterOf([f], { next_lesson_on: { from: '2027-01-04', to: '2027-01-10' } }, typeOf), { field: 'next_lesson_on', op: 'range', from: '2027-01-04', to: '2027-01-11' });
});

test('G-PCW-23: a count filters as a number; a stored field wins over a column of the same name', () => {
  const m = meta([{ name: 'pairs', kind: 'count', type: 'int', label: 'Pairs' }, { name: 'level', kind: 'label', type: 'date', label: 'Not this' }], { pairs: ['in'], level: ['in'] });
  assert.equal(shown({ field: 'pairs', kind: 'chips', options: ['0', '1'] }, m)?.type, 'int');
  assert.equal(fieldOf(m, 'level')?.type, 'text');
});

test('G-PCW-23: no type, no served operator or a kind that does not fit: no widget', () => {
  const m = meta([{ name: 'mystery', kind: 'computed', type: null, label: 'Mystery' }, NEXT], { mystery: ['range'], next_lesson_on: ['in'] });
  assert.equal(shown({ field: 'mystery', kind: 'date_range' }, m), null);
  assert.equal(shown({ field: 'mystery', kind: 'chips', options: ['a'] }, meta([{ name: 'mystery', kind: 'computed', type: null }], { mystery: ['in'] })), null, 'a column of no type is no field, even for chips');
  assert.equal(shown({ field: 'next_lesson_on', kind: 'date_range' }, m), null, 'range is not served');
  assert.equal(shown({ field: 'next_lesson_on', kind: 'chips' }, m), null, 'chips do not fit a date');
  assert.equal(shown({ field: 'absent', kind: 'date_range' }, meta(undefined, { absent: ['range'] })), null, 'an older server sends no read_model');
});
