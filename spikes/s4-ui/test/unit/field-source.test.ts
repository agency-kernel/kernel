// ADR 035: what a picker asks for when its field declares a source, and what a changed parent clears. The server's own
// check is crates/server/tests/field_sources.rs; here, that the form never offers more, and sends the clear.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { addedRecord, clearedBy, clearedValues, edited, filledBy, keptArgs, likeArgs, missingWords, newEdit, onlyArgs, optionText, otherAsked, pickerArgs, sameText, type Source, waitingFor } from '../../web/src/blocks/picker/logic.ts';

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

test('a choice fills by the closed operations, never a locked field, and drops what depended on a filled one', () => {
  const t: any = { ...target, display: '{label}' };
  const s = src({
    fill: [
      { pick: '$label', to: 'title' },
      { pick: 'stage', map: { a: 'one' }, else: 'other', to: 'band' },
      { join: ['code', 'cycle'], with: ' / ', to: 'summary' },
      { split: 'range', on: '-', to: ['low', 'high'] },
      { pick: 'code', to: 'kept_code' },
      { pick: 'unseen', to: 'notes' },
    ],
    locked: ['kept_code'],
  });
  const row = { label: 'Maths', stage: 'b', code: 'M1', cycle: null, range: '3 - 6 - 9' };
  assert.deepEqual(filledBy(s, t, row), { title: 'Maths', band: 'other', summary: 'M1', low: '3', high: '6 - 9' });
  assert.deepEqual(filledBy(s, t, { ...row, stage: '', range: '' }), { title: 'Maths', band: null, summary: 'M1', low: null, high: null });

  const meta: any = { fields: [{ name: 'item_id' }, { name: 'band' }, { name: 'room_id', label_column: 'room_label', source: src({ depends: [{ on: 'band', match: 'cycle' }] }) }] };
  const cur = { values: { band: 'one', room_id: 'r', room_label: 'Room', title: 'Old' }, labels: { room_id: 'Room' }, touched: new Set<string>(), byHand: new Set<string>() };
  const next = edited(meta, cur, ['item_id', 'band', 'room_id'], 'item_id', 'i1', 'Maths', { band: 'other', title: 'Maths' });
  assert.deepEqual(next.values, { item_id: 'i1', band: 'other', room_id: null, room_label: null, title: 'Old' }, 'only what the form shows is filled');
  assert.deepEqual([...next.touched].sort(), ['band', 'item_id', 'room_id']);
  assert.deepEqual(next.labels, { room_id: '', item_id: 'Maths' });
});

test('the same choice fills nothing again; an automatic one leaves what the person wrote, not an earlier copy', () => {
  const shown = ['type_id', 'act_id', 'words'];
  const fill = (v: string) => ({ words: v });
  let cur = edited(null, newEdit({}), shown, 'type_id', 't', 'Sport', fill('Sport'));
  cur = edited(null, cur, shown, 'words', 'mine');
  assert.equal(edited(null, cur, shown, 'type_id', 't', 'Sport', fill('Sport')).values.words, 'mine', 'the same choice');
  assert.equal(edited(null, cur, shown, 'act_id', 'a', 'Clay', fill('Clay'), true).values.words, 'mine', 'an automatic choice');
  cur = edited(null, cur, shown, 'type_id', 'u', 'Art', fill('Art'));
  assert.equal(cur.values.words, 'Art', "the person's own new choice replaces it");
  assert.equal(edited(null, cur, shown, 'act_id', 'a', 'Clay', fill('Clay'), true).values.words, 'Clay', 'a copy is replaced');
});

test('"Other": its words are asked for once it is chosen, kept when the record holds some, taken back by a choice', () => {
  const meta: any = { fields: [{ name: 'club_id', source: src({ other: 'club_other' }) }, { name: 'club_other' }, { name: 'city' }] };
  const shown = ['club_id', 'club_other', 'city'];
  const asked = (values: object, labels: Record<string, string> = {}) => otherAsked(meta, shown, values as any, labels, 'club_other');
  assert.equal(otherAsked(meta, shown, {}, {}, 'city'), undefined);
  assert.equal(asked({}), false);
  assert.equal(asked({ club_id: null }, { club_id: 'Other' }), true);
  assert.equal(asked({ club_other: 'Abroad' }), true);
  assert.equal(asked({ club_id: 'c1' }, { club_id: 'North' }), false);
  assert.deepEqual(missingWords(meta, shown, { club_id: null, club_other: ' ' }, { club_id: 'Other' }), ['club_other']);
  assert.deepEqual(missingWords(meta, shown, { club_id: null, club_other: 'Abroad' }, { club_id: 'Other' }), []);
  assert.deepEqual(filledBy(src({ other: 'club_other' }), target, { label: 'North' }), { club_other: null });
});

test('adding to the list: the record fits the source, and an entry that differs in case or spacing is the same one', () => {
  const s = src({ where: { kind: 'activity' }, live: ['active'], depends: [{ on: 'type_id', match: 'link_id', or_empty: false, when_empty: 'none' }] });
  assert.deepEqual(addedRecord(s, { type_id: 't1' }, 'label', '  Bow  making '), { kind: 'activity', link_id: 't1', label: 'Bow making' });
  assert.equal(addedRecord(s, {}, 'label', 'Bow making'), null, 'no parent yet');
  assert.equal(addedRecord(src({ depends: [{ on: 'kind', match: 'cycle', map: { a: ['x', 'y'] }, or_empty: false, when_empty: 'none' }] }), { kind: 'a' }, 'label', 'x'), null, 'a mapped parent names no one value');
  assert.ok(sameText(' judo  KIDS', 'Judo kids'));
  assert.ok(!sameText('Judo', 'Judo 2'));
  const like = likeArgs(s, { type_id: 't1' }, target, 'Judo');
  assert.equal(like.q, 'Judo');
  assert.ok(!like.filter.includes('active'), 'an archived entry is found too');
});

test('a list parent asks for a target that fits one of its values', () => {
  const s = src({ depends: [{ on: 'modes', match: 'modes', or_empty: true, when_empty: 'any' }] });
  const asked = (values: Record<string, unknown>) => pickerArgs(s, values, null as any, '');
  const target: any = { list: { operators: { modes: ['contains_any'], cycle: ['in'] } } };
  const filter = (x: Source, values: Record<string, unknown>) => JSON.parse(pickerArgs(x, values, target, '')!.filter ?? 'null');
  assert.equal(asked({ modes: ['remote'] }), null, 'no target yet');
  assert.deepEqual(filter(s, { modes: ['in_person', 'remote'] }), { or: [{ field: 'modes', op: 'contains_any', values: ['in_person', 'remote'] }, { field: 'modes', op: 'is_empty' }] });
  assert.equal(filter(s, { modes: [] }), null, 'an empty list lifts the filter');
  const mapped = src({ depends: [{ on: 'modes', match: 'cycle', map: { a: ['x', 'y'], b: ['y'] } }] });
  assert.deepEqual(filter(mapped, { modes: ['a', 'b', 'c'] }), { field: 'cycle', op: 'in', values: ['x', 'y'] });
  assert.equal(pickerArgs(mapped, { modes: ['c'] }, target, ''), null, 'no line for any of them');
});
