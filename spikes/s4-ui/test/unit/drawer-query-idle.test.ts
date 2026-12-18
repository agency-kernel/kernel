// G9: a page data entry that reads a drawer's `open_on` argument waits while it is absent; other entries never do.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { idleEntries } from '@s4/runtime';

const root = { type: 'stack', id: 'root', children: [{ type: 'region', id: 'rec', drawer: { open_on: 'id', close: { route: 'page.x' } }, children: [] }] };
const data = {
  rec: { args: { id: 'params.id' } },
  calc: { args: { f: 'params.id == "" ? "a" : params.id' } },
  filtered: { args: { 'f.cohort': 'params.cohort' } },
  plain: {},
};

test('G9 an entry reading a closed drawer argument waits; an argument no drawer opens never does', () => {
  assert.deepEqual([...idleEntries(root, data, {})].sort(), ['calc', 'rec'], 'G9: IDLE WHILE CLOSED');
  assert.deepEqual([...idleEntries(root, data, { id: '' })].sort(), ['calc', 'rec'], 'an empty argument is absent');
  assert.deepEqual([...idleEntries(root, data, { id: 'l-1' })], [], 'opened: every entry runs');
  assert.deepEqual([...idleEntries({ type: 'stack', id: 'root', children: [] }, data, {})], [], 'no drawer: nothing waits');
});
