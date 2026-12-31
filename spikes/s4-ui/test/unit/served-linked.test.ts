// k-filter-ui part 2 (ADR 039 decision 7): a linked filter's choices are read under its parent's value, and its value is
// cleared when that value changes (down a chain); a filter that leaves values out (`not_in`) is drawn as choices and sends
// `not_in`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, servedFields, kindOfServed, type ServedFilter } from '@s4/runtime';
import { byTerm, clearLinked, filterOf, noteOf, opsOf, readsValues, startOf, stateOf, termOf, valuesFilter, withLocked, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';

const it = (x: Partial<ServedFilter> & { id: string; field: string }): ServedFilter => ({ look: 'list', op: 'in', ...x });
const typeOf = () => 'text';

test('LINKED: a parent is named by its field; one left out narrows nothing', () => {
  const { fields } = servedFields([
    it({ id: 'f_region', field: 'region' }),
    it({ id: 'f_city', field: 'city', parent: 'f_region' }),
    it({ id: 'f_school', field: 'school_id', look: 'list', op: 'eq', parent: 'f_city' }),
    // its parent is a number range this renderer does not draw: left out, so it narrows nothing
    it({ id: 'f_n', field: 'pupils', look: 'range', op: 'range' }),
    it({ id: 'f_site', field: 'site_id', parent: 'f_n' }),
    // a parent that is not served
    it({ id: 'f_dept', field: 'dept', parent: 'f_gone' }),
  ]) as { fields: PanelField[] };
  const by = Object.fromEntries(fields.map((f) => [f.field, f.served?.by]));
  assert.deepEqual([by.region, by.city, by.school_id], [undefined, 'region', 'city'], 'LINKED: A PARENT IS NAMED BY ITS FIELD');
  assert.deepEqual([by.site_id, by.dept], [undefined, undefined], 'LINKED: A PARENT LEFT OUT NARROWS NOTHING');
});

test('LINKED: a linked filter\'s choices are read under its parent\'s value, with a picked set', () => {
  const { fields } = servedFields([it({ id: 'f_region', field: 'region' }), it({ id: 'f_city', field: 'city', parent: 'f_region', values: { pick: ['a', 'b'] } })]) as { fields: PanelField[] };
  const [region, city] = fields;
  assert.equal(byTerm(city, fields, {}, typeOf), null);
  const by = byTerm(city, fields, { region: { values: ['north'] } }, typeOf);
  assert.deepEqual(by, { field: 'region', op: 'in', values: ['north'] }, 'LINKED: THE PARENT\'S VALUE IS THE TERM');
  assert.equal(valuesFilter(city, by), JSON.stringify({ and: [{ field: 'city', op: 'in', values: ['a', 'b'] }, { field: 'region', op: 'in', values: ['north'] }] }), 'LINKED: CHOICES ARE READ UNDER THE PARENT');
  assert.equal(valuesFilter(region, null), null);
  // a field with a list of its own is read too when it is linked: only the server knows which of its values remain
  const own = { name: 'city', type: 'text', nullable: false, required: false, label: 'City', rules: {}, options: [{ value: 'a', label: 'A' }] } as any;
  assert.equal(readsValues(city, own, { fields: [own], status_field: null, states: [] } as any, true), true, 'LINKED: A LINKED FILTER READS ITS CHOICES');
  // its parent holding nothing, it offers its own list, all of it
  const all = servedFields([it({ id: 'f_region', field: 'region' }), it({ id: 'f_city', field: 'city', parent: 'f_region' })]).fields[1] as PanelField;
  assert.equal(readsValues(all, own, { fields: [own], status_field: null, states: [] } as any, false), false, 'LINKED: NOTHING IN THE PARENT, THE WHOLE LIST');
  assert.equal(readsValues(region, own, { fields: [own], status_field: null, states: [] } as any), false);
});

test('LINKED: a parent that changes clears its children, down the chain; a locked one keeps its default', () => {
  const { fields } = servedFields([
    it({ id: 'f_region', field: 'region' }),
    it({ id: 'f_city', field: 'city', parent: 'f_region' }),
    it({ id: 'f_school', field: 'school_id', op: 'eq', parent: 'f_city' }),
    it({ id: 'f_level', field: 'level' }),
  ]) as { fields: PanelField[] };
  const prev = { region: { values: ['north'] }, city: { values: ['a'] }, school_id: { value: 's1' }, level: { values: ['x'] } };
  const next = clearLinked(fields, prev, { ...prev, region: { values: ['south'] } }, typeOf);
  assert.deepEqual(next, { region: { values: ['south'] }, level: { values: ['x'] } }, 'LINKED: A CHANGED PARENT CLEARS ITS CHILDREN');
  // a change to the child itself clears only what is under it
  assert.deepEqual(clearLinked(fields, prev, { ...prev, city: { values: ['b'] } }, typeOf), { region: { values: ['north'] }, city: { values: ['b'] }, level: { values: ['x'] } }, 'LINKED: A CHANGED CHILD CLEARS ONLY BELOW IT');
  // nothing changed: nothing cleared
  assert.deepEqual(clearLinked(fields, prev, prev, typeOf), prev);
  // an unrelated filter changing clears nothing
  assert.deepEqual(clearLinked(fields, prev, { ...prev, level: { values: ['y'] } }, typeOf), { ...prev, level: { values: ['y'] } });
  const locked = servedFields([it({ id: 'f_region', field: 'region' }), it({ id: 'f_city', field: 'city', parent: 'f_region', default: ['a'], locked: true })]).fields as PanelField[];
  const start = startOf(locked);
  assert.deepEqual(withLocked(locked, clearLinked(locked, { region: { values: ['n'] }, ...start }, { region: { values: ['s'] }, ...start }, typeOf), start), { region: { values: ['s'] }, city: { values: ['a'] } }, 'LINKED: A LOCKED CHILD KEEPS ITS DEFAULT');
});

test('NOT_IN: a filter that leaves values out is drawn as choices and sends not_in, and reads back', () => {
  assert.equal(kindOfServed('chips', 'not_in'), 'chips');
  assert.equal(kindOfServed('list', 'not_in'), 'chips');
  const [f] = servedFields([it({ id: 'f_out', field: 'level', look: 'chips', op: 'not_in', default: ['adult'] })]).fields as PanelField[];
  assert.equal(f.op, 'not_in');
  assert.deepEqual(opsOf('chips', 'text', 'not_in'), ['not_in']);
  assert.deepEqual(opsOf('chips', 'many', 'not_in'), [], 'NOT_IN: NOT ON A LIST OF VALUES');
  assert.deepEqual(termOf(f, { values: ['adult', 'high'] }, 'text'), { field: 'level', op: 'not_in', values: ['adult', 'high'] }, 'NOT_IN: SENDS NOT_IN');
  assert.deepEqual(startOf([f]), { level: { values: ['adult'] } }, 'NOT_IN: ITS DEFAULT HOLDS');
  assert.deepEqual(filterOf([f], startOf([f]), typeOf), { field: 'level', op: 'not_in', values: ['adult'] });
  // a filter set elsewhere reads back only into the widget of its own operator
  assert.deepEqual(stateOf([f], { field: 'level', op: 'not_in', values: ['adult'] }), { level: { values: ['adult'] } });
  assert.equal(stateOf([f], { field: 'level', op: 'in', values: ['adult'] }), null, 'NOT_IN: AN IN TERM IS NOT READ AS NOT_IN');
  assert.equal(stateOf([{ field: 'level', kind: 'chips' }], { field: 'level', op: 'not_in', values: ['adult'] }), null, 'NOT_IN: A NOT_IN TERM IS NOT READ AS IN');
});

test('LINKED: the clearing goes past an empty link, and stops at a locked one holding its default', () => {
  const chain = (locked: boolean) =>
    servedFields([
      it({ id: 'f_region', field: 'region' }),
      it({ id: 'f_city', field: 'city', parent: 'f_region', ...(locked ? { default: ['a'], locked: true } : {}) }),
      it({ id: 'f_school', field: 'school_id', op: 'eq', parent: 'f_city' }),
    ]).fields as PanelField[];
  const open = chain(false);
  const prev = { region: { values: ['north'] }, school_id: { value: 's1' } };
  assert.deepEqual(clearLinked(open, prev, { ...prev, region: { values: ['south'] } }, typeOf), { region: { values: ['south'] } }, 'LINKED: THE CLEARING GOES PAST AN EMPTY LINK');
  const fixed = chain(true);
  const start = startOf(fixed);
  const held = { region: { values: ['north'] }, city: { values: ['a'] }, school_id: { value: 's1' } };
  assert.deepEqual(clearLinked(fixed, held, { ...held, region: { values: ['south'] } }, typeOf, start), { region: { values: ['south'] }, city: { values: ['a'] }, school_id: { value: 's1' } }, 'LINKED: A LOCKED LINK STOPS THE CLEARING');
});

test('LINKED: one filter per field: a second on the same field is left out', () => {
  const { fields } = servedFields([it({ id: 'f_in', field: 'level', look: 'chips', op: 'in' }), it({ id: 'f_out', field: 'level', look: 'chips', op: 'not_in' }), it({ id: 'f_mode', field: 'mode' })]);
  assert.deepEqual(fields.map((f) => [f.field, f.served.id]), [['level', 'f_in'], ['mode', 'f_mode']], 'LINKED: ONE FILTER PER FIELD');
});

test('LINKED: one filter per field: a locked one is the one kept, so what the agency fixed still filters the list', () => {
  const { fields } = servedFields([it({ id: 'f_st', field: 'status', look: 'chips', op: 'in' }), it({ id: 'f_fix', field: 'status', look: 'chips', op: 'in', default: ['active'], locked: true }), it({ id: 'f_mode', field: 'mode' })]);
  assert.deepEqual(fields.map((f) => [f.field, f.served.id]), [['status', 'f_fix'], ['mode', 'f_mode']], 'LINKED: A LOCKED FILTER IS THE ONE KEPT ON ITS FIELD');
  assert.deepEqual(startOf(fields as PanelField[]), { status: { values: ['active'] } }, 'LINKED: THE LOCKED DEFAULT STILL STARTS THE LIST');
});

test('LINKED: only a busy read of values is asked again, and not waited on after the last try', async () => {
  const tenant = { tenant: 't', commands: [], queries: {} } as any;
  const real = globalThis.fetch;
  try {
    let n = 0;
    globalThis.fetch = (async () => (n++, new Response(JSON.stringify({ code: 'filter.values_too_slow', params: {} }), { status: 503 }))) as any;
    const api: any = createRecordsApi(tenant, ['manager'], 'http://api.test', 't');
    assert.equal(await api.values('learner', 'level'), null);
    assert.equal(n, 1, 'LINKED: A TOO SLOW READ IS NOT ASKED AGAIN');
    n = 0;
    globalThis.fetch = (async () => (n++, new Response(JSON.stringify({ code: 'filters.busy', params: {} }), { status: 503 }))) as any;
    const t0 = Date.now();
    assert.equal(await api.values('learner', 'level'), null);
    assert.equal(n, 3, 'LINKED: A BUSY READ IS ASKED THREE TIMES');
    assert.ok(Date.now() - t0 < 1200, 'LINKED: NO WAIT AFTER THE LAST TRY');
  } finally {
    globalThis.fetch = real;
  }
});

test('review #469, 2: a read of the choices that failed is said, on a filter with no parent too', () => {
  const ctx = { s: (_k: string, f: string) => f };
  assert.equal(noteOf(ctx, false, true, false), 'The choices could not be read.', 'REVIEW 469: A FAILED READ IS SAID WITHOUT A PARENT');
  assert.equal(noteOf(ctx, true, true, false), 'The choices could not be read.');
  assert.equal(noteOf(ctx, true, false, false), '…');
  assert.equal(noteOf(ctx, false, false, true), 'None for this choice.');
  assert.equal(noteOf(ctx, false, false, false), null);
});
