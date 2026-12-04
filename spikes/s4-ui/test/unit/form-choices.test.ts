// G66: a command input's choices follow the record (a session's mode) and form@2's `required_if` marks a field
// required while another holds a value. Both are display only: the server refuses the write all the same.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS } from '@s4/schema';
import { DOWNGRADERS } from '@s4/compiler';
import { formFieldMeta, offered, requiredIf, type EntityMeta } from '@s4/runtime';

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
