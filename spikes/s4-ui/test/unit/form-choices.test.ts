// G66: a command input's choices follow the record (a session's mode) and form@2's `required_if` marks a field
// required while another holds a value. Both are display only: the server refuses the write all the same.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS } from '@s4/schema';
import { DOWNGRADERS } from '@s4/compiler';
import { formFieldMeta, offered, requiredIf, type EntityMeta } from '@s4/runtime';
import { edited, newEdit, pickerArgs, sourceOf } from '../../web/src/blocks/picker/logic.ts';

const reason = {
  name: 'reason',
  type: 'text',
  label: 'Reason',
  required: true,
  options: ['provider_unavailable', 'site_closed', 'other'].map((value) => ({ value, label: value })),
  choices: { by: 'delivery_mode', lists: { in_person: ['provider_unavailable', 'site_closed', 'other'], remote: ['provider_unavailable', 'other'] } },
};
const meta = { entity: 'occurrence', fields: [], commands: { cancel: { label: 'Cancel', from: [], fields: [], inputs: [reason] } } } as unknown as EntityMeta;

test('an input with choices offers the list of the record value, and none while it is unknown', () => {
  const values = (row?: Record<string, unknown>) => formFieldMeta(meta, 'occurrence.cancel', 'reason', row)?.options.map((o) => o.value);
  assert.deepEqual(values({ delivery_mode: 'remote' }), ['provider_unavailable', 'other']);
  assert.deepEqual(values({ delivery_mode: 'in_person' }), ['provider_unavailable', 'site_closed', 'other']);
  assert.deepEqual(values({}), [], 'no mode yet: nothing to offer, never the whole closed list');
  assert.deepEqual(values({ delivery_mode: 'hybrid' }), []);
  // an input without choices offers all its options
  assert.equal(offered({ ...reason, choices: null }, { delivery_mode: 'remote' }).length, 3);
});

test('an input that writes a reference with a source offers what the server says for this command', () => {
  const source = { where: {}, live: ['active'], depends: [{ match: 'list_code', values: ['absence_provider'], or_empty: false }], code: null };
  const input = { name: 'reason_id', type: 'uuid', label: 'Reason', required: false, options: [], ref: 'option_value', source };
  const m = { ...meta, commands: { absent: { label: 'Absent', from: [], fields: [], inputs: [input, reason] } } } as unknown as EntityMeta;
  const f = formFieldMeta(m, 'occurrence.absent', 'reason_id');
  assert.deepEqual([f?.ref, sourceOf(f)], ['option_value', source]);
  const target = { entity: 'option_value', fields: [{ name: 'list_code', type: 'text', rules: {} }], status_field: 'status', list: { filter: ['list_code', 'status'] } } as unknown as EntityMeta;
  assert.match(JSON.stringify(pickerArgs(sourceOf(f), {}, target, '')), /list_code.*absence_provider/, 'the picker asks that list and waits for no field');
  assert.equal(sourceOf(formFieldMeta(m, 'occurrence.absent', 'reason')), undefined);
});

test('required_if holds only while the other field has the value', () => {
  const f = { field: 'detail', required_if: { field: 'reason', equals: 'other' } };
  assert.equal(requiredIf(f, { reason: 'other' }), true);
  assert.equal(requiredIf(f, { reason: 'site_closed' }), false);
  assert.equal(requiredIf(f, {}), false);
  assert.equal(requiredIf('detail', { reason: 'other' }), false);
});

const form = (fields: unknown[]) => ({ entity: 'occurrence', mode: 'edit', command: 'occurrence.cancel', layout: [{ fields }] });

test('form@2 takes required_if on another field of the form, and form@1 drops it', () => {
  const ok = form(['reason', { field: 'detail', required_if: { field: 'reason', equals: 'other' } }]);
  assert.equal(BLOCK_PROPS['form@2'].safeParse(ok).success, true);
  for (const bad of [
    form(['reason', { field: 'detail', required_if: { field: 'nosuch', equals: 'other' } }]),
    form(['reason', { field: 'detail', required_if: { field: 'detail', equals: 'other' } }]),
    form(['reason', { field: 'detail', required_if: { field: 'reason' } }]),
  ])
    assert.equal(BLOCK_PROPS['form@2'].safeParse(bad).success, false, JSON.stringify(bad));
  const down = DOWNGRADERS['form@2'](ok);
  assert.deepEqual(down.layout[0].fields, ['reason', { field: 'detail' }]);
});

test('a suggestion fills even when its text was typed already; typing it fills nothing, a repeated choice neither', () => {
  const source = (connector?: string) => ({ where: {}, live: [], depends: [], fill: [], locked: [], ...(connector ? { connector } : {}) });
  const field = (name: string, s?: object) => ({ name, type: 'text', nullable: true, required: false, label: name, rules: {}, source: s });
  const meta = { fields: [field('line', source('address')), field('town'), field('kind', source())] } as unknown as EntityMeta;
  const typed = edited(meta, newEdit({}), ['line', 'town', 'kind'], 'line', '1 Quay Street');
  assert.equal(typed.values.town, undefined);
  const picked = edited(meta, typed, ['line', 'town', 'kind'], 'line', '1 Quay Street', undefined, { town: 'Rivertown' });
  assert.equal(picked.values.town, 'Rivertown', 'the suggestion filled nothing');
  const bare = { town: null };
  const next = edited(meta, picked, ['line', 'town', 'kind'], 'line', 'Mill Farm', undefined, bare);
  assert.equal(next.values.town, null, 'the town of another address stays');
  const wrote = edited(meta, picked, ['line', 'town', 'kind'], 'town', 'Hillside');
  const kept = edited(meta, wrote, ['line', 'town', 'kind'], 'line', 'Mill Farm', undefined, bare);
  assert.equal(kept.values.town, 'Hillside', 'a suggestion without a town empties what the person wrote');
  const again = edited(meta, { ...picked, values: { ...picked.values, kind: 'k' } }, ['line', 'town', 'kind'], 'kind', 'k', undefined, { town: 'Elsewhere' });
  assert.equal(again.values.town, 'Rivertown', 'the same choice filled again');
});
