// G-PCW-19: filter-panel@1's `ranges` widget offers named ranges of a number (a matching status: « waiting » at 0
// active pairs, « paired » at 1 or more), one pressed at a time, each sent as the field's `range` (from inclusive, to
// exclusive) and read back from it; the schema and the compiler refuse what could not filter a number.
process.env.TZ = 'Europe/Paris';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS } from '@s4/schema';
import type { EntityMeta } from '@s4/runtime';
import { activeCount, fieldOf, filterOf, shown, stateOf, wireType, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';
import { bundleFor } from './helpers.ts';

const meta: EntityMeta = {
  entity: 'individual', label: 'Person', states: [], commands: {},
  fields: [
    { name: 'hours_target', type: 'decimal', nullable: true, required: false, label: 'Hours', rules: {}, options: [] },
    { name: 'entered_on', type: 'date', nullable: true, required: false, label: 'Entered', rules: {}, options: [] },
  ],
  list: { search: [], filter: [], sort: [], operators: { pairs_received: ['eq', 'range'], hours_target: ['eq', 'range'], entered_on: ['range', 'relative'] } },
  read_model: [{ name: 'pairs_received', kind: 'count', type: 'int', label: 'Pairs received' }],
};
const MATCH: PanelField = { field: 'pairs_received', kind: 'ranges', label: 'Matching', ranges: [{ label: 'Waiting', from: 0, to: 1 }, { label: 'Paired', from: 1 }] };
const typeOf = (n: string) => wireType(fieldOf(meta, n));

test('G-PCW-19: A NAMED RANGE SENDS ITS RANGE', () => {
  assert.ok(shown(MATCH, meta), 'a count (read model) takes named ranges');
  assert.deepEqual(filterOf([MATCH], { pairs_received: { range: '0' } }, typeOf), { field: 'pairs_received', op: 'range', from: 0, to: 1 });
  assert.deepEqual(filterOf([MATCH], { pairs_received: { range: '1' } }, typeOf), { field: 'pairs_received', op: 'range', from: 1 });
  assert.equal(filterOf([MATCH], { pairs_received: { range: '' } }, typeOf), null, 'pressed again: none');
  assert.equal(filterOf([MATCH], { pairs_received: { range: '7' } }, typeOf), null, 'a range the field does not list sends nothing');
  assert.equal(activeCount([MATCH], { pairs_received: { range: '1' } }, typeOf), 1);
});

test('G-PCW-19: A FILTER READS BACK AS ITS NAMED RANGE, AND ONE SET ELSEWHERE IS REPORTED', () => {
  assert.deepEqual(stateOf([MATCH], { field: 'pairs_received', op: 'range', from: 1 }), { pairs_received: { range: '1' } });
  assert.deepEqual(stateOf([MATCH], { field: 'pairs_received', op: 'range', from: 0, to: 1 }), { pairs_received: { range: '0' } });
  assert.equal(stateOf([MATCH], { field: 'pairs_received', op: 'range', from: 2 }), null, 'a range set elsewhere is reported, not guessed');
});

test('G-PCW-19: a decimal sends a fraction as decimal text; a date takes no named ranges', () => {
  const hours: PanelField = { field: 'hours_target', kind: 'ranges', ranges: [{ label: 'Light', to: 2.5 }, { label: 'Full', from: 10 }] };
  assert.deepEqual(filterOf([hours], { hours_target: { range: '0' } }, typeOf), { field: 'hours_target', op: 'range', to: '2.5' });
  assert.deepEqual(filterOf([hours], { hours_target: { range: '1' } }, typeOf), { field: 'hours_target', op: 'range', from: 10 });
  assert.deepEqual(stateOf([hours], { field: 'hours_target', op: 'range', to: '2.5' }), { hours_target: { range: '0' } });
  assert.equal(shown({ field: 'entered_on', kind: 'ranges', ranges: [{ label: 'x', from: 1 }] }, meta), null);
});

test('G-PCW-19: the schema wants ranges on a ranges widget only, each with a bound, from below to', () => {
  const ok = (fl: unknown) => BLOCK_PROPS['filter-panel@1'].safeParse({ targets: ['list'], fields: [fl] }).success;
  assert.ok(ok(MATCH));
  assert.ok(!ok({ field: 'pairs_received', kind: 'ranges' }), 'a ranges widget lists its ranges');
  assert.ok(!ok({ field: 'level', kind: 'chips', ranges: [{ label: 'x', from: 1 }] }), 'ranges belong to a ranges widget');
  assert.ok(!ok({ ...MATCH, ranges: [{ label: 'Nothing' }] }), 'a range has a bound');
  assert.ok(!ok({ ...MATCH, ranges: [{ label: 'Upside down', from: 3, to: 1 }] }), 'from is below to');
  assert.ok(!ok({ ...MATCH, ranges: Array.from({ length: 9 }, (_, i) => ({ label: `r${i}`, from: i })) }), 'at most 8');
});

test('G-PCW-19: THE COMPILER REFUSES NAMED RANGES OVER A DATE, AND OVER A FIELD NOT SERVED RANGE', () => {
  const add = (fl: any) => (f: any) =>
    f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], fields: [fl] } });
  const onDate = bundleFor('oakridge-tutoring', add({ field: 'birth_date', kind: 'ranges', ranges: [{ label: 'x', from: 1 }] })).errors;
  assert.ok(onDate.some((e) => e.code === 'ui.filter.ranges_not_number' && e.params.field === 'birth_date'), JSON.stringify(onDate));
  const onText = bundleFor('oakridge-tutoring', add({ field: 'level', kind: 'ranges', ranges: [{ label: 'x', from: 1 }] })).errors;
  assert.ok(onText.some((e) => e.code === 'ui.filter.bad_operator' && e.params.field === 'level' && e.params.op === 'range'), JSON.stringify(onText));
});
