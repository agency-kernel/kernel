// ds-paging-web: the page sizes a reader may choose, and the page a list goes to when they do.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pageAtSize, pageSizes } from '@s4/runtime';

test('page sizes: the reader\'s choice, else the page\'s, else the agency\'s, never above the largest', () => {
  const agency = { size: 25, sizes: [10, 25, 50, 100], max: 60 };
  assert.deepEqual(pageSizes(undefined, agency, ''), { size: 25, sizes: [10, 25, 50] }, 'NO SIZE ABOVE THE LARGEST');
  assert.equal(pageSizes(100, agency, '').size, 60, 'A PAGE\'S OWN SIZE NEVER PASSES THE LARGEST');
  assert.deepEqual(pageSizes(5, agency, '').sizes, [5, 10, 25, 50], 'the list\'s own size is a choice');
  assert.equal(pageSizes(undefined, agency, '50').size, 50);
  assert.equal(pageSizes(undefined, agency, '7').size, 25, 'ONLY A SIZE THAT IS OFFERED');
  assert.deepEqual(pageSizes(undefined, undefined, '50'), { size: 25, sizes: [] }, 'an older server: 25, no choice');
  assert.deepEqual(pageSizes(undefined, { ...agency, sizes: [] }, ''), { size: 25, sizes: [] }, 'an agency that offers none');
});

test('page sizes: another size keeps the first row shown on the page', () => {
  assert.equal(pageAtSize(2, 25, 10), 5);
  assert.equal(pageAtSize(5, 10, 25), 2);
  assert.equal(pageAtSize(0, 25, 100), 0);
});
