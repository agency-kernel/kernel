// G104: a table's fixed `filter` arg (page spec) and the filter its controls add (filter bar, saved view) both apply:
// the block sends one filter, the AND of both, never the control's alone in place of the fixed one.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { andFilters, withControls } from '@s4/runtime';

const remote = { field: 'modes', op: 'contains_any', values: ['remote'] };
const active = { field: 'status', op: 'eq', value: 'active' };
const fixed = JSON.stringify({ and: [remote, active] });
const school = JSON.stringify({ field: 'school_id', op: 'eq', value: 's1' });
const paging = { offset: '0', limit: '25' };

test('a fixed filter alone is sent as is', () => {
  assert.equal(withControls({ filter: fixed }, paging).filter, fixed);
  assert.equal(andFilters(fixed, ''), fixed);
  assert.equal(andFilters(fixed, undefined), fixed);
});

test('a page-state filter alone is sent as is', () => {
  assert.equal(withControls({}, { ...paging, filter: school }).filter, school);
  assert.equal(andFilters('', school), school);
  assert.equal(withControls({}, paging).filter, undefined);
});

test('both: the AND of the fixed filter and the page-state filter, top-level ANDs flattened', () => {
  assert.deepEqual(JSON.parse(withControls({ filter: fixed }, { ...paging, filter: school }).filter), { and: [remote, active, JSON.parse(school)] });
  const one = JSON.stringify(remote);
  assert.deepEqual(JSON.parse(andFilters(one, school)), { and: [remote, JSON.parse(school)] });
  // An OR from the bar stays one node inside the AND.
  const or = { or: [JSON.parse(school), { field: 'school_id', op: 'is_empty' }] };
  assert.deepEqual(JSON.parse(andFilters(one, JSON.stringify(or))), { and: [remote, or] });
  // Text that is not JSON is not dropped: the server refuses the request instead of widening it.
  assert.equal(andFilters('{bad', school), `{"and":[{bad,${school}]}`);
});

test("the fixed contains_any condition survives a page-state filter, and the other fixed args stay", () => {
  const args = withControls({ filter: JSON.stringify(remote), 'f.level': 'b1' }, { ...paging, q: 'ana', sort: '-name', filter: school });
  const sent = JSON.parse(args.filter);
  assert.ok(sent.and.some((n: unknown) => JSON.stringify(n) === JSON.stringify(remote)));
  assert.equal(args['f.level'], 'b1');
  assert.deepEqual({ q: args.q, sort: args.sort, offset: args.offset, limit: args.limit }, { q: 'ana', sort: '-name', ...paging });
});
