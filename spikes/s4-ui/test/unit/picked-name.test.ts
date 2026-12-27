// k-picker-cleared-name: the name a reference picker shows (web and native share `pickedName`). The reader's own pick,
// else the record's label column only while the reader made no choice of their own; a read-only field shows the
// record's. A choice cleared before the record arrives never brings the record's old name back over a null value.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { pickedName } from '@s4/runtime';

test('the picker shows the reader’s own choice, else the record’s name; a cleared choice never brings the old name back', () => {
  const row = { referent_id: 'r-old', referent_label: 'Old Name' };
  assert.equal(pickedName('referent_id', {}, row, 'referent_label'), 'Old Name', 'no choice yet: the record’s name');
  assert.equal(pickedName('referent_id', { referent_id: 'New Name' }, row, 'referent_label'), 'New Name', 'the reader’s pick');
  // cleared, then the record (with its old label) arrives: the merge keeps the reader's null, not the label column
  assert.equal(pickedName('referent_id', { referent_id: '' }, { referent_id: null, referent_label: 'Old Name' }, 'referent_label'), undefined, 'A CLEARED CHOICE SHOWS NO OLD NAME');
  assert.equal(pickedName('referent_id', { referent_id: 'New Name' }, row, 'referent_label', true), 'Old Name', 'a read-only field shows the record’s');
  // cleared, then a form rule makes the field read-only: it draws its stored value, so it shows the stored record's name
  assert.equal(pickedName('referent_id', { referent_id: '' }, { referent_id: null, referent_label: null }, 'referent_label', true, row), 'Old Name', 'A READ-ONLY FIELD SHOWS THE STORED NAME');
  assert.equal(pickedName('referent_id', {}, row, null), undefined, 'no label column, no name');
  assert.equal(pickedName('referent_id', {}, { referent_label: '' }, 'referent_label'), undefined);
});

// The native form draws the name `pickedName` gives (pre-review F1, F2): a renderer that stops calling it fails here.
const { createElement: h } = await import('react');
const { html, recordsCtx } = await import('./native-render.ts');
const { FormView } = await import('../../native/src/blocks/records/form.tsx');

test('the native form shows no old name after a clear, and the stored name once a rule makes the field read-only', () => {
  const field = { name: 'referent_id', type: 'uuid', nullable: true, required: false, label: 'Referent', rules: {}, options: [], ref: { entity: 'individual' }, label_column: 'referent_label' };
  const node = { id: 'n1', block: 'form@2', props: { entity: 'pair', mode: 'edit', record: 'r1', command: 'pair.update', layout: [{ fields: [{ field: 'referent_id', picker: { query: 'q.people' } }] }] } };
  const stored = { id: 'r1', referent_id: 'r-old', referent_label: 'Old Name' };
  const view = (rules: Record<string, unknown>) => html(h(FormView as any, {
    node, ctx: recordsCtx(), meta: { entity: 'pair', label: '', fields: [field], states: [], commands: {} },
    values: { referent_id: null, referent_label: null }, labels: { referent_id: '' }, outcome: null, rules,
    touched: new Set(['referent_id']), afterSubmit: false, state: 'idle', enabled: true, stored, change() {}, submit() {},
  }));
  assert.ok(!view({}).includes('Old Name'), 'NATIVE FORM: A CLEARED CHOICE SHOWS NO OLD NAME');
  assert.ok(view({}).includes('ff-referent_id'), 'the picker is drawn');
  assert.ok(view({ referent_id: { visible: true, required: false, read_only: true } }).includes('Old Name'), 'NATIVE FORM: A READ-ONLY FIELD SHOWS THE STORED NAME');
});
