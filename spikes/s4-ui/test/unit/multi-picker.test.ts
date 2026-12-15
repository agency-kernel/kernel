// G79: several references in one field. The value is a list of ids (a json list as the server answers it); adding
// keeps each id once, at the end; removing drops it. The filter bar's "contains any of" term goes on the wire as
// `contains_any` with the chosen values, and comes back from a saved filter as the same draft.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { draftOf, emptyTerm, termOf } from '@s4/runtime';
import { added, idsOf, removed } from '../../web/src/multi-picker.tsx';

test('the value is a list of ids; adding keeps each once; removing drops it', () => {
  assert.deepEqual(idsOf(['a', 'b']), ['a', 'b']);
  assert.deepEqual(idsOf('["a","b"]'), ['a', 'b'], 'a json text list');
  assert.deepEqual(idsOf(null), []);
  assert.deepEqual(idsOf('a'), [], 'one plain id is not a list');
  assert.deepEqual(idsOf(['a', 3, '', null]), ['a'], 'only non-empty strings');
  assert.deepEqual(added(['a'], 'b'), ['a', 'b']);
  assert.deepEqual(added(['a', 'b'], 'a'), ['a', 'b']);
  assert.deepEqual(removed(['a', 'b'], 'a'), ['b']);
});

test('contains any of: on the wire as contains_any with the values; back from a saved filter as the same draft', () => {
  const d = { ...emptyTerm('subject_ids'), op: 'contains_any' as const, values: ['r1', 'r2'] };
  const t = termOf(d, 'json');
  assert.deepEqual(t, { field: 'subject_ids', op: 'contains_any', values: ['r1', 'r2'] });
  assert.equal(termOf({ ...d, values: [] }, 'json'), null, 'nothing chosen: no term');
  assert.deepEqual(draftOf(t), [[d]]);
});
