// RULE-LST-004: a list's search as removable chips, one search a line; the last line is what is being typed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { addChip, chipsOf, dropChip, typedOf, typeOver } from '@s4/runtime';
import { BLOCK_PROPS } from '@s4/schema';

test('a chip is added once, taken away alone, and typing leaves the chips', () => {
  let q = addChip(typeOver('', ' Chloé Laurent '));
  assert.deepEqual([chipsOf(q), typedOf(q)], [['Chloé Laurent'], '']);
  q = typeOver(q, 'Mor');
  assert.equal(q, 'Chloé Laurent\nMor', 'TYPING DROPS THE CHIPS');
  q = addChip(q);
  assert.equal(addChip(typeOver(q, 'Mor')), q, 'A SEARCH IS KEPT TWICE');
  assert.equal(addChip(q), q, 'an empty search is none');
  assert.equal(dropChip(typeOver(q, 'x'), 0), 'Mor\nx', 'ANOTHER CHIP GOES');
  assert.equal(dropChip(dropChip(q, 0), 0), '');
});

test('a list asks for chips; one that does not keeps the plain box', () => {
  const t = (search: object) => BLOCK_PROPS['table@2'].safeParse({ query: 'q.list', columns: ['a'], search }).success;
  assert.ok(t({ chips: true }) && t({}));
  assert.ok(!t({ chips: 'yes' }));
});
