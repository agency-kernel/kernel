// G-PCL-30: a duration setting in a unit people read; the stored value stays in the key's unit.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { durationText, readable, stored, storedText, unitName, unitsFrom } from '@s4/runtime';

test('G-PCL-30: A STORED DURATION READS IN THE LARGEST WHOLE UNIT', () => {
  assert.deepEqual(readable(10080, 'minutes'), { amount: 7, unit: 'days' });
  assert.deepEqual(readable(120, 'minutes'), { amount: 2, unit: 'hours' });
  assert.deepEqual(readable(90, 'minutes'), { amount: 90, unit: 'minutes' });
  assert.deepEqual(readable(0, 'minutes'), { amount: 0, unit: 'minutes' });
  assert.deepEqual(readable(86400, 'seconds'), { amount: 1, unit: 'days' });
  assert.deepEqual(readable(36, 'hours'), { amount: 36, unit: 'hours' });
});

test('G-PCL-30: AN ENTERED AMOUNT IS STORED IN THE KEY\'S UNIT', () => {
  assert.equal(stored(7, 'days', 'minutes'), 10080);
  assert.equal(stored(2, 'hours', 'minutes'), 120);
  assert.equal(stored(1.5, 'hours', 'minutes'), 90);
  assert.equal(stored(30, 'minutes', 'minutes'), 30);
  // an int key is never sent a fraction
  assert.equal(stored(0.5, 'minutes', 'minutes'), 1);
});

test('G-PCL-30: only the key\'s unit and larger ones are offered', () => {
  assert.deepEqual(unitsFrom('minutes'), ['minutes', 'hours', 'days']);
  assert.deepEqual(unitsFrom('days'), ['days']);
});

test('G-PCL-30: the words are the locale\'s', () => {
  assert.equal(storedText(10080, 'minutes', 'en'), '7 days');
  assert.equal(durationText(1, 'hours', 'en'), '1 hour');
  assert.equal(storedText(10080, 'minutes', 'fr').replace(/\s/g, ' '), '7 jours');
  assert.equal(unitName('days', 'en'), 'days');
});
