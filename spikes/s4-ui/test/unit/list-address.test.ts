// ds-paging-web: a list's controls in the address.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { addressKey, listParams, markTyped, plainNames, splitLists, typedState, withTyped } from '@s4/runtime';
import { parseHash } from '@s4/runtime/host';

test('list address: a list\'s controls are told apart from the page\'s parameters, and written back the same', () => {
  const at = splitLists(new URLSearchParams('id=l1&list.page=3&list.f.status=active&other.sort=-name'));
  assert.deepEqual(at.args, { id: 'l1' });
  assert.deepEqual(at.lists, { list: { page: '3', 'f.status': 'active' }, other: { sort: '-name' } });
  assert.deepEqual(splitLists(listParams(at.lists)).lists, at.lists);
  assert.deepEqual(parseHash('#/page.learners?id=l1&list.page=3', 'page.home'), { page: 'page.learners', args: { id: 'l1' } }, 'THE PAGE NEVER SEES A LIST\'S CONTROLS');
});

const META = { fields: [{ name: 'status', type: 'text', options: [{ value: 'active', label: 'Active' }] }, ...[['last_name', 'text'], ['phone', 'text'], ['remote', 'bool'], ['tutor_id', 'uuid'], ['day', 'date'], ['seen_at', 'timestamp']].map(([name, type]) => ({ name, type, options: [] }))], states: [{ value: 'open' }], status_field: 'stage' };
const ID = '0190b0c0-0000-7000-8000-000000000001';

test('list address: what a person typed is in the tab\'s history entry, never in the address', () => {
  const pf = JSON.stringify({ field: 'last_name', op: 'contains', value: 'Someone' });
  const kept = { q: 'someone', page: '2', 'f.last_name': 'Someone', 'f.status': 'active', pf };
  const lists = { list: markTyped(kept, META) };
  assert.deepEqual(listParams(lists), [['list.page', '2'], ['list.f.status', 'active']], 'WHAT IS TYPED IS NOT IN THE ADDRESS');
  const [A, B] = ['["north","sub:a"]', '["north","sub:b"]'];
  const state = typedState({ kept: 1 }, lists, A);
  assert.equal(state?.kept, 1, 'what else the entry holds stays');
  assert.deepEqual(plainNames(withTyped(splitLists(listParams(lists)).lists, state, A).list), kept);
  assert.deepEqual(withTyped({ list: { page: '2' } }, state, B), { list: { page: '2' } }, 'WHAT ANOTHER PERSON TYPED IS NOT SHOWN');
  assert.deepEqual(plainNames(withTyped({ list: { page: '2' } }, typedState(state, { list: { page: '2' } }, A), A).list), { page: '2' }, 'a cleared search leaves the entry');
  assert.deepEqual([typedState(null, {}, A), withTyped({}, null, A)], [null, {}]);
  assert.deepEqual(withTyped({}, typedState(null, { list: {} }, A), A), { list: {} }, 'A LIST SHOWN AT ITS FIRST STATE IS KNOWN');
  assert.equal(addressKey({ page: '2', q: '' }), addressKey({ page: '2' }));
});

test('list address: a filter\'s value is in the address only when the page offered it', () => {
  const at = (v: Record<string, string>, meta: typeof META | null = META) => Object.keys(markTyped(v, meta))[0];
  const pf = (t: unknown) => at({ pf: JSON.stringify(t) });
  for (const [k, v] of [['f.status', 'active'], ['f.stage', 'open'], ['f.remote', 'true'], ['f.tutor_id', ID], ['f.day', '2026-12-26'], ['f.seen_at', '2026-12-26T08:00:00Z']]) assert.equal(at({ [k]: v }), k, `${k}=${v}`);
  for (const [k, v] of [['f.status', 'Someone'], ['f.last_name', 'Someone'], ['f.phone', '0612345678'], ['f.last_name', '2014-05-04'], ['f.last_name', 'true'], ['f.last_name', ID], ['f.day', '2014']]) assert.equal(at({ [k]: v }), `~${k}`, `TYPED TEXT ${k}=${v}`);
  assert.equal(at({ 'f.status': 'active' }, null), '~f.status', 'nothing known of the field: as if typed');
  assert.equal(pf({ and: [{ field: 'status', op: 'in', values: ['active'] }, { field: 'hours', op: 'range', from: 2 }] }), 'pf');
  assert.equal(pf({ and: [{ field: 'status', op: 'in', values: ['active'] }, { or: [{ field: 'last_name', op: 'contains', value: 'Someone' }] }] }), '~pf', 'TYPED TEXT IN A PANEL');
  assert.equal(pf({ not: { field: 'day', op: 'relative', span: 'last_days', n: 7 } }), 'pf', 'a span the panel offers');
  for (const t of [{ field: 'status', op: 'contains', text: 'Someone' }, { text: 'Someone' }, { and: ['Someone'] }, 'Someone', { field: 'day', op: 'relative', span: 'Someone' }, { field: 'status', op: 'in', values: 'Someone' }])
    assert.equal(pf(t), '~pf', `A PLACE NOT KNOWN COUNTS AS TYPED: ${JSON.stringify(t)}`);
  assert.equal(at({ pf: 'not json' }), '~pf');
});
