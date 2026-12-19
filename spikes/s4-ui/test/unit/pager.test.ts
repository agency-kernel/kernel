// G-PCC-PW5: the numbered pager's page buttons and its "Go to" entry.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { activeFilters, goToPage, pageCount, pageItems } from '@s4/runtime';

test('G-PCC-PW5 pageItems: first, last, the current page and its neighbours, gaps between', () => {
  assert.deepEqual(pageItems(0, 1), [0]);
  assert.deepEqual(pageItems(0, 7), [0, 1, 2, 3, 4, 5, 6], 'PW5: FEW PAGES ALL SHOWN');
  assert.deepEqual(pageItems(5, 10), [0, 'gap', 4, 5, 6, 'gap', 9], 'PW5: GAPS AROUND THE CURRENT PAGE');
  assert.deepEqual(pageItems(0, 10), [0, 1, 'gap', 9]);
  assert.deepEqual(pageItems(9, 10), [0, 'gap', 8, 9]);
  assert.deepEqual(pageItems(3, 10), [0, 1, 2, 3, 4, 'gap', 9], 'PW5: ONE PAGE LEFT OUT IS SHOWN, NOT A GAP');
  assert.deepEqual(pageItems(6, 10), [0, 'gap', 5, 6, 7, 8, 9], 'PW5: ONE PAGE LEFT OUT ON THE RIGHT IS SHOWN, NOT A GAP');
  assert.deepEqual(pageItems(0, 0), []);
});

test('G-PCC-PW5 goToPage: the reader\'s number, held to the pages', () => {
  assert.equal(goToPage('3', 10), 2, 'PW5: GO TO IS 1-BASED');
  assert.equal(goToPage('40', 10), 9, 'PW5: PAST THE LAST GOES TO THE LAST');
  assert.equal(goToPage('0', 10), 0);
  assert.equal(goToPage('', 10), null);
  assert.equal(goToPage('2.5', 10), null);
  assert.equal(goToPage('abc', 10), null);
  assert.equal(pageCount(0, 25), 1);
  assert.equal(pageCount(51, 25), 3);
});

test('G-PCC-PW5 activeFilters: how many filters are set, an empty one not', () => {
  assert.equal(activeFilters({}), 0);
  assert.equal(activeFilters({ level: 'middle', mode: '', status: undefined }), 1, 'PW5: AN EMPTY FILTER IS NOT SET');
  assert.equal(activeFilters({ level: 'middle', mode: 'remote' }), 2);
});
