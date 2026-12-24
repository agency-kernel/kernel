// ADR 035: what a picker asks for when its field declares a source, and what a changed parent clears. The server's own
// check is crates/server/tests/field_sources.rs; here, that the form never offers more, and sends the clear.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { clearedBy, clearedValues, keptArgs, onlyArgs, optionText, pickerArgs, waitingFor, type Source } from '../../web/src/blocks/picker/logic.ts';

const target: any = { status_field: 'status', list: { operators: { modes: ['contains_any'], link_id: ['in'], cycle: ['in'] } } };
const src = (s: Partial<Source>): Source => ({ where: {}, live: [], depends: [], ...s });
const filterOf = (a: Record<string, string> | null) => (a?.filter ? JSON.parse(a.filter) : undefined);

test('no source: the search as before', () => {
  assert.deepEqual(pickerArgs(undefined, {}, null, ''), {});
  assert.deepEqual(pickerArgs(undefined, {}, null, 'ju'), { q: 'ju' });
});

test('the parent, the fixed values and the live states go in one filter; an empty parent asks nothing', () => {
  const s = src({ where: { kind: 'activity' }, live: ['active'], depends: [{ on: 'type_id', match: 'link_id' }] });
  assert.equal(pickerArgs(s, {}, target, ''), null);
  assert.deepEqual(waitingFor(s, { type_id: '' }), ['type_id']);
  assert.deepEqual(filterOf(pickerArgs(s, { type_id: 't1' }, target, '')), {
    and: [{ field: 'kind', op: 'eq', value: 'activity' }, { field: 'status', op: 'in', values: ['active'] }, { field: 'link_id', op: 'in', values: ['t1'] }],
  });
  // a choice held from before need not be live
  assert.deepEqual(filterOf(keptArgs(s, { type_id: 't1' }, target, ['a'])), {
    and: [{ and: [{ field: 'kind', op: 'eq', value: 'activity' }, { field: 'link_id', op: 'in', values: ['t1'] }] }, { field: 'id', op: 'in', values: ['a'] }],
  });
});

test('a map gives the values, a value outside it nothing; roles come resolved; none set passes with or_empty', () => {
  const s = src({ depends: [{ on: 'kind', match: 'cycle', map: { tutor: ['pro'] } }, { match: 'modes', values: ['remote'], or_empty: true }] });
  assert.equal(pickerArgs(s, { kind: 'staff' }, target, ''), null);
  assert.deepEqual(filterOf(pickerArgs(s, { kind: 'tutor' }, target, '')), {
    and: [{ field: 'cycle', op: 'in', values: ['pro'] }, { or: [{ field: 'modes', op: 'contains_any', values: ['remote'] }, { field: 'modes', op: 'is_empty' }] }],
  });
  assert.equal(pickerArgs(src({ depends: [{ match: 'modes', values: [] }] }), {}, target, ''), null, 'a role with no value');
});

test('least text, search fields, order and page size', () => {
  const s = src({ search: { fields: ['label'], min_length: 2, page_size: 20, sort: 'label' } });
  assert.equal(pickerArgs(s, {}, target, 'j'), null);
  assert.deepEqual(pickerArgs(s, {}, target, 'ju'), { filter: JSON.stringify({ field: 'label', op: 'contains', value: 'ju' }), sort: 'label', limit: '20' });
});

test('the only option is looked for when nothing is chosen, whatever the least text', () => {
  const s = src({ auto_select: true, search: { min_length: 3 }, depends: [{ on: 'type_id', match: 'link_id' }] });
  assert.equal(onlyArgs(s, null, {}, target), null);
  assert.equal(onlyArgs(s, 'a', { type_id: 't' }, target), null);
  assert.equal(onlyArgs(s, null, { type_id: 't' }, target)?.limit, '2');
  assert.equal(onlyArgs({ ...s, auto_select: false }, null, { type_id: 't' }, target), null);
});

test('a changed parent clears what depends on it, and on that, with the label shown for it; a list is pruned instead', () => {
  const f = (name: string, on?: string, more = {}) => ({ name, label: name, rules: {}, source: on ? src({ depends: [{ on, match: 'x' }] }) : null, ...more });
  const meta: any = { fields: [f('a'), f('b', 'a', { label_column: 'b_label' }), f('c', 'b'), f('l', 'a', { rules: { multiple: true } }), f('z', 'a')] };
  assert.deepEqual(clearedBy(meta, 'a', ['a', 'b', 'c', 'l']), ['b', 'c'], 'z is not in the form');
  assert.deepEqual(clearedBy(meta, 'c', ['a', 'b', 'c']), []);
  assert.deepEqual(clearedValues(meta, ['b', 'c']), { b: null, b_label: null, c: null });
});

test('an option shows its label in the reader\'s language, else the label template, else the display', () => {
  const t: any = { ...target, display: '{label}' };
  const s = src({ search: { labels: 'labels' } });
  const row = { label: 'Yes', labels: { fr: 'Oui', 'de-AT': 'Ja' } };
  assert.deepEqual(['fr', 'fr-CA', 'de-AT', 'de', 'en'].map((l) => optionText(s, t, row, l)), ['Oui', 'Oui', 'Ja', 'Yes', 'Yes']);
  assert.equal(optionText(s, t, { label: 'Yes', labels: null }, 'fr'), 'Yes');
  assert.equal(optionText(src({ search: { label: '{label}!' } }), t, row, 'fr'), 'Yes!');
  assert.equal(optionText(undefined, t, row, 'fr'), 'Yes', 'only where the source declares it');
});
