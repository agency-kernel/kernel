// G-RESP-2: the order in which a wide list's columns give way, and the size classes at which a list collapses to cards.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS } from '@s4/schema';
import { cardsAt, hideOrder } from '../../web/src/blocks/table/logic.ts';

test('G-RESP-2: the highest priority number hides first, a tie the later column; columns without one never hide', () => {
  const cols = ['name', { field: 'email', priority: 3 }, { field: 'phone', priority: 7 }, { field: 'city', priority: 3 }, { field: 'status' }];
  assert.deepEqual(hideOrder(cols), [2, 3, 1]);
  assert.deepEqual(hideOrder(['a', { field: 'b' }]), []);
});

test('G-RESP-2: collapse_at widens the cards view from a phone to a tablet; never without collapse: cards', () => {
  assert.equal(cardsAt('cards', undefined, 'compact'), true);
  assert.equal(cardsAt('cards', undefined, 'medium'), false);
  assert.equal(cardsAt('cards', 'medium', 'medium'), true);
  assert.equal(cardsAt('cards', 'medium', 'expanded'), false);
  assert.equal(cardsAt('cards', 'expanded', 'expanded'), true);
  assert.equal(cardsAt('cards', 'expanded', 'large'), false);
  assert.equal(cardsAt(undefined, 'medium', 'compact'), false);
});

test('G-RESP-2: priority is 1 to 9 and collapse_at a size class up to expanded', () => {
  const ok = (p: unknown) => BLOCK_PROPS['table@2'].safeParse(p).success;
  assert.ok(ok({ query: 'q.x', columns: [{ field: 'a', priority: 1 }, { field: 'b', priority: 9 }], collapse: 'cards', collapse_at: 'expanded' }));
  assert.equal(ok({ query: 'q.x', columns: [{ field: 'a', priority: 0 }] }), false);
  assert.equal(ok({ query: 'q.x', columns: [{ field: 'a', priority: 10 }] }), false);
  assert.equal(ok({ query: 'q.x', columns: ['a'], collapse_at: 'large' }), false);
});
