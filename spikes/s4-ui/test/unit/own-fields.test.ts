// ADR 038 in the runtime: a tenant's fields are taken apart when they arrive and put together when they are sent.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { changedOwn, flattened, nested, savedOver, tenantDetail, tenantForm, withTenantFields, type EntityMeta } from '@s4/runtime';

const own = { name: 'x.badge', code: 'badge', type: 'text', label: 'Badge', required: false, rules: {}, options: [] };
const meta = withTenantFields({ entity: 'learner', label: 'Learner', fields: [], states: [], commands: {}, own_fields: [own] } as unknown as EntityMeta);
const form = { entity: 'learner', mode: 'edit', command: 'learner.update', layout: [{ fields: ['name'] }], own_fields: { group: 'More' } };
const can = { 'learner.update': true };

test('a record is flattened and a write nested; one without such fields is the same object', () => {
  assert.deepEqual(flattened({ id: '1', x: { a: 1, ok: true } }), { id: '1', x: { a: 1, ok: true }, 'x.a': 1, 'x.ok': true });
  assert.deepEqual(nested({ name: 'n', 'x.a': '', 'x.b': 2 }), { name: 'n', x: { a: null, b: 2 } });
  const plain = { name: 'n' };
  assert.equal(nested(plain), plain);
  assert.equal(flattened(plain), plain);
});

test('a form that does not ask for them, waits for its record or is a self edit shows none', () => {
  const row = { id: '1', 'x.badge': null, can };
  assert.deepEqual(tenantForm(form, meta, row).p.layout.at(-1), { group: 'More', fields: ['x.badge'] });
  const none = (p: any, r: any) => assert.equal(tenantForm(p, meta, r).p.layout.length, 1);
  none({ ...form, own_fields: undefined }, row);
  none(form, undefined);
  none(form, { id: '1', can });
  none({ ...form, self_update: ['name'] }, { ...row, can: { 'learner.self_update': true } });
  assert.equal(tenantForm({ ...form, mode: 'create', command: 'learner.create' }, meta, undefined).p.layout.length, 2);
  assert.equal(tenantDetail({ sections: [], own_fields: { label: 'More' } }, meta, { id: '1' }).p.sections!.length, 0);
});

test('an edit sends the fields that differ from what is stored; a create all it holds', () => {
  const x = { badge: null, fee: '1.0000', shades: ['a'] };
  const body = { name: 'n', version: 3, 'x.badge': '', 'x.fee': '1.0000', 'x.shades': ['a'] };
  assert.deepEqual(changedOwn(body, 'edit', { x }), { name: 'n', version: 3 }, 'UNCHANGED SENT');
  assert.deepEqual(changedOwn({ ...body, 'x.fee': '', 'x.shades': ['a', 'b'] }, 'edit', { x }), { name: 'n', version: 3, 'x.fee': '', 'x.shades': ['a', 'b'] });
  assert.equal(changedOwn(body, 'create', { x }), body);
  assert.equal(changedOwn(body, 'edit', {}), body, 'nothing known to be stored: all is sent');
});

test('a form that stays after its save compares with what it saved: a value put back is a change', () => {
  const after = savedOver({ 'x.badge': 'B1', version: 3, x: { badge: 'B1' } }, { version: 4, x: { badge: 'B2' } });
  assert.equal(after.version, 4);
  assert.deepEqual(changedOwn({ 'x.badge': 'B1' }, 'edit', after), { 'x.badge': 'B1' }, 'PUT BACK, NOT SENT');
});

test('a retired choice is offered only where the record holds it', () => {
  const colour = { ...own, name: 'x.colour', type: 'choice', options: [{ value: 'red', label: 'Red', retired: false }, { value: 'old', label: 'Old', retired: true }] };
  const m = withTenantFields({ entity: 'learner', label: 'Learner', fields: [], states: [], commands: {}, own_fields: [colour] } as unknown as EntityMeta);
  const offered = (v: string) => tenantForm(form, m, { id: '1', 'x.colour': v, can }).meta!.fields[0].options.map((o) => o.value);
  assert.deepEqual(offered('red'), ['red'], 'RETIRED CHOICE OFFERED');
  assert.deepEqual(offered('old'), ['red', 'old']);
});
