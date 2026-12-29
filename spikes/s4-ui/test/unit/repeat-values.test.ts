// What the forms of a repeat tell each other (ADR 035): in one form per row, what the same field holds in the other
// rows, saved or typed, and the longer page a picker reads to leave it out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { heldValues, placed, placeOf, repeatValues } from '@s4/runtime';
import { withRoom } from '../../runtime/src/repeat-hook.ts';

test('a row is told what the other rows hold in the same field of the same form', () => {
  const v = repeatValues();
  let told = 0;
  const stop = v.subscribe(() => told++);
  v.tell('f', 'r1', { site_id: 'b', other_id: 'x' });
  v.tell('f', 'r2', { site_id: 'a' });
  v.tell('f', 'r3', { site_id: null });
  v.tell('f', 'r4', { site_id: '' });
  v.tell('g', 'r2', { site_id: 'z' });
  assert.deepEqual(v.others('f', 'r3', 'site_id'), ['a', 'b'], 'DISTINCT OTHERS: an empty answer is no choice');
  assert.deepEqual(v.others('f', 'r1', 'site_id'), ['a'], 'DISTINCT OWN: a row left out its own choice');
  v.tell('f', 'r2', { site_id: 'c' });
  assert.deepEqual(v.others('f', 'r1', 'site_id'), ['c'], 'DISTINCT CHANGED: a choice given back stayed out');
  v.tell('f', 'r2', null);
  assert.deepEqual(v.others('f', 'r1', 'site_id'), [], 'DISTINCT GONE: a form no longer drawn still holds its choice');
  assert.equal(told, 7);
  stop();
  v.tell('f', 'r1', {});
  assert.equal(told, 7);
});

test('a row knows its place, and no binding or copy of the row shows it', () => {
  const place = { key: 'r1', values: repeatValues() };
  const row = placed({ id: 'r1' } as any, place);
  assert.equal(placeOf({ item: row }), place);
  assert.equal(JSON.stringify(row), '{"id":"r1"}');
  assert.deepEqual([placeOf({}), placeOf({ item: { id: 'r1' } })], [null, null]);
});

test('a picker asks for as many more as it will leave out', () => {
  const ctx = { api: { queries: { short: { args: { limit: '10' } }, plain: {} } } } as any;
  const paging = { size: 40, sizes: [], max: 100 };
  assert.deepEqual(withRoom({ q: 'no', limit: '5' }, 2, ctx, 'short', paging), { q: 'no', limit: '7' }, 'DISTINCT ROOM: the source has its own page size');
  assert.deepEqual(withRoom({}, 2, ctx, 'short', paging), { limit: '12' }, 'DISTINCT ROOM: the query has its own');
  assert.deepEqual(withRoom({}, 2, ctx, 'plain', paging), { limit: '42' }, 'DISTINCT ROOM: else the agency’s');
  assert.deepEqual(withRoom({ q: 'no' }, 0, ctx, 'short', paging), { q: 'no' }, 'nothing taken, nothing changed');
  assert.equal(withRoom(null, 2, ctx, 'short', paging), null, 'a picker that waits still waits');
});

const field = (picker: object) => ({ field: 'site_id', picker: { query: 'q.org_units.list', ...picker } });
test('a field nobody sees holds what the write would leave in the record', () => {
  const layout = [{ fields: [field({ distinct_in_repeat: true }), 'notes'] }];
  const held = (more: object, when_hidden = 'clear') =>
    heldValues({ layout, mode: 'edit', meta: { fields: [{ name: 'site_id', form: { when_hidden } }] } as any, drawn: { site_id: 'typed', notes: 'x' }, hidden: new Set(), states: {}, stored: { site_id: 'saved' }, ...more }).site_id;
  const off = { states: { site_id: { visible: false, required: false, read_only: false, sent: false } } };
  assert.equal(held({}), 'typed');
  assert.equal(held(off), null, 'DISTINCT CLEARED: a choice nobody can see stayed taken');
  assert.equal(held(off, 'keep'), 'saved', 'DISTINCT KEPT: a choice the record keeps was offered');
  assert.equal(held({ ...off, stored: undefined }, 'keep'), null);
  assert.equal(held({ hidden: new Set(['site_id']) }), 'typed', 'DISTINCT EDIT: an edit sends what its show_if hides');
  assert.equal(held({ hidden: new Set(['site_id']), mode: 'create' }), null, 'DISTINCT CREATE: a create does not send it');
});
