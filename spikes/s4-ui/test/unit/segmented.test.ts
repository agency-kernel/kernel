// The segmented widget (block B8): when a field shows as a segmented row, how the keyboard moves (a radio group's
// rules), and that a second press clears only a nullable field.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SEGMENTED_MAX_OPTIONS } from '@s4/schema';
import { choose, moveTo, segmentedFits } from '../../web/src/blocks/segmented/logic.ts';

const opts = (n: number) => Array.from({ length: n }, (_, i) => ({ value: String(i), label: `L${i}` }));

test('a segmented row holds 2 to 5 labelled options; anything else keeps the usual input', () => {
  assert.equal(SEGMENTED_MAX_OPTIONS, 5);
  assert.equal(segmentedFits(opts(2)), true);
  assert.equal(segmentedFits(opts(5)), true);
  assert.equal(segmentedFits(opts(1)), false);
  assert.equal(segmentedFits(opts(6)), false);
  assert.equal(segmentedFits(undefined), false);
  assert.equal(segmentedFits([{ value: 'a', label: '' }, { value: 'b', label: 'B' }]), false);
  assert.equal(segmentedFits([{ value: 1, label: 'A' }, { value: 'b', label: 'B' }]), false);
});

test('arrows wrap, Home and End jump, other keys do nothing', () => {
  assert.equal(moveTo(0, 'ArrowRight', 3), 1);
  assert.equal(moveTo(2, 'ArrowRight', 3), 0);
  assert.equal(moveTo(0, 'ArrowLeft', 3), 2);
  assert.equal(moveTo(1, 'ArrowUp', 3), 0);
  assert.equal(moveTo(1, 'ArrowDown', 3), 2);
  assert.equal(moveTo(1, 'Home', 3), 0);
  assert.equal(moveTo(0, 'End', 3), 2);
  assert.equal(moveTo(-1, 'ArrowRight', 3), 0, 'nothing chosen yet: the first');
  assert.equal(moveTo(-1, 'ArrowLeft', 3), 2, 'nothing chosen yet: the last');
  assert.equal(moveTo(0, 'Enter', 3), null);
  assert.equal(moveTo(0, 'ArrowRight', 0), null);
});

test('a second press on the chosen option clears a nullable field only', () => {
  assert.equal(choose('a', 'a', true), null);
  assert.equal(choose('a', 'a', false), 'a');
  assert.equal(choose('a', 'b', true), 'b');
  assert.equal(choose(null, 'b', false), 'b');
});
