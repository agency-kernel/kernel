// The old and new values in a record's history (fx-scr-timeline): in words, references by name, never an id.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { changeText, NAMES_MAX, namesNeeded, shownChanges } from '@s4/runtime';
import { html, recordsCtx, textOf } from './native-render.ts';

const { HistoryView } = await import('../../native/src/blocks/records/history.tsx');
const f = (name: string, label: string, extra = {}) => ({ name, type: 'text', nullable: true, required: false, label, rules: {}, options: [], ...extra });
const META: any = {
  entity: 'person',
  label: 'Person',
  status_field: 'status',
  states: [{ value: 'draft', label: 'Being written' }, { value: 'active', label: 'Active' }],
  fields: [f('city', 'Town'), f('kind', 'Kind', { options: [{ value: 'a', label: 'Volunteer' }, { value: 'b', label: 'Employee' }] }), f('site_id', 'Branch', { type: 'uuid', ref: 'site' }), f('status', 'State'), f('born_on', 'Born', { type: 'date' })],
  commands: {},
};
const entry = (changes: object[], over = {}): any => ({ id: 'h1', at: '2027-01-25T10:00:00Z', action: 'update', by_me: true, cause: 'user', from_state: null, to_state: null, inputs: null, changes, ...over });

test('a changed value reads as the page writes it; a reference by its name', () => {
  const say = (c: any, names = {}) => ['from', 'to'].map((s) => changeText(META, c, s as any, names, (_, v) => `<${v}>`, '(not shown)')).join(' > ');
  assert.equal(say({ field: 'city', from: null, to: 'Lyon' }), '— > <Lyon>');
  assert.equal(say({ field: 'site_id', from: 's1', to: 's2' }, { 'site/s1': 'North' }), 'North > (not shown)', 'AN ID IS SHOWN FOR A RECORD WITHOUT A NAME');
  assert.equal(say({ field: 'site_id', from: ['s1', 's2'], to: [] }, { 'site/s1': 'North', 'site/s2': 'South' }), 'North, South > —');
});

test('each name is asked for once, and only so many', () => {
  assert.deepEqual(namesNeeded([entry([{ field: 'site_id', from: 's1', to: 's2' }]), entry([{ field: 'site_id', from: 's2', to: null }, { field: 'city', from: 'x', to: 'y' }])], META), ['site/s1', 'site/s2']);
  const many = Array.from({ length: 100 }, (_, i) => entry([{ field: 'site_id', from: null, to: `s${i}` }]));
  assert.equal(namesNeeded(many, META).length, NAMES_MAX, 'A LONG HISTORY ASKS FOR EVERY NAME');
});

test('the state is said once', () => {
  const c = [{ field: 'status', from: 'draft', to: 'active' }];
  assert.deepEqual(shownChanges(entry(c, { from_state: 'draft', to_state: 'active' }), META), [], 'THE STATE IS SAID TWICE');
  assert.equal(shownChanges(entry(c), META).length, 1);
});

test('native: the values under their entry, and a server that sends none', () => {
  const node = { type: 'block', id: 'trail', block: 'history@1', props: { query: 'q.x' }, actions: [] };
  const draw = (rows: object[]) => textOf(html(h(HistoryView, { node, ctx: recordsCtx(), meta: META, data: { res: { rows, can: {} }, loading: false, error: null } as any })));
  const out = draw([entry([{ field: 'kind', from: 'a', to: 'b' }, { field: 'site_id', from: null, to: 's1' }])]);
  assert.match(out, /Kind: Volunteer → Employee/, 'THE PHONE LEAVES THE CHANGES OUT');
  assert.match(out, /Branch: — → \(not shown\)/);
  assert.match(draw([entry([{ field: 'born_on', from: '2009-03-04', to: '2010-03-04' }])]), /Born: 03\/04\/2009 → 03\/04\/2010/, 'A CHANGED YEAR IS NOT SHOWN');
  const { changes: _, ...older } = entry([]);
  assert.ok(draw([older]).includes('You'));
});
