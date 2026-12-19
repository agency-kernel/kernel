// G47: a ranked list shows each row's position: offset plus index plus one, ties on the ranked field sharing a rank.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { podiumOf, rankField, ranks } from '../../web/src/blocks/table/logic.ts';
import { TableProps } from '@s4/schema';

const rows = (...v: (number | null)[]) => v.map((n, i) => ({ id: String(i), done: n }));

test('G47: positions follow the page offset', () => {
  assert.deepEqual(ranks(rows(9, 7, 5), 'done', 0), [1, 2, 3]);
  assert.deepEqual(ranks(rows(9, 7, 5), 'done', 25), [26, 27, 28], 'G47: the second page goes on from the offset');
});

test('G47: rows with an equal ranked value share the rank of the first of them', () => {
  assert.deepEqual(ranks(rows(9, 7, 7, 5, 5, 5, 1), 'done', 0), [1, 2, 2, 4, 4, 4, 7], 'G47: ties share a rank (1, 2, 2, 4)');
  // empty values never tie: each is its own place
  assert.deepEqual(ranks(rows(3, null, null), 'done', 0), [1, 2, 3]);
  // without a ranked field every row is its own place
  assert.deepEqual(ranks(rows(7, 7), undefined, 0), [1, 2]);
});

test('G47: the ranked field is the declared one, else the sort field without its direction', () => {
  assert.equal(rankField({ by: 'done' }, '-name'), 'done');
  assert.equal(rankField({}, '-sessions_done'), 'sessions_done');
  assert.equal(rankField({}, undefined), undefined);
  assert.equal(rankField(undefined, 'x'), undefined);
});

test('G47: the first places are the podium', () => {
  assert.deepEqual([1, 2, 3, 4].map((n) => podiumOf(n)), [1, 2, 3, undefined]);
  assert.equal(podiumOf(1, 0), undefined, 'G47: podium 0 marks none');
});

test('G47: the table takes a rank with a label, a field and a podium of at most 5', () => {
  const base = { query: 'q.x', columns: ['name'] };
  assert.ok(TableProps.safeParse({ ...base, rank: { by: 'done', podium: 3, label: 'Place' } }).success);
  assert.ok(!TableProps.safeParse({ ...base, rank: { podium: 6 } }).success);
  assert.ok(!TableProps.safeParse({ ...base, rank: { size: 1 } }).success);
});
