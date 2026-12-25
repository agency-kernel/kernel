// k-user-prefs (b): the keys a list's list/cards choice is kept under, and what is read back.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keptLayout, layoutKey } from '../../web/src/blocks/table/logic.ts';

test('a list keeps its choice under list_layout.<route>.<id>, in the kept keys alphabet', () => {
  assert.equal(layoutKey('page.learners', 'list'), 'list_layout.page.learners.list');
  assert.equal(layoutKey('Page.Learners', 'My List'), 'list_layout.page.learners.my_list');
  assert.equal(layoutKey('page.learners', '***'), null, 'an id with nothing of the alphabet');
  assert.equal(layoutKey('', 'list'), null);
});

test('only table or cards is read back, for the list asked', () => {
  const key = 'list_layout.page.learners.list';
  assert.equal(keptLayout({ [key]: 'cards' }, key), 'cards');
  assert.equal(keptLayout({ [key]: 'table' }, key), 'table');
  assert.equal(keptLayout({ [key]: 'grid' }, key), null);
  assert.equal(keptLayout({ 'list_layout.page.other.list': 'cards' }, key), null, 'another list');
  assert.equal(keptLayout(null, key), null);
  assert.equal(keptLayout({ [key]: 'cards' }, null), null);
});
