// filter-panel@1's `values` widget offers the values a list's own rows hold in a field (docs/filters.md, `/values`),
// read when the reader opens it: what it sends, what it lists, how it asks the server, and what the compiler refuses.
process.env.TZ = 'Europe/Paris';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { BLOCK_PROPS } from '@s4/schema';
import { createRecordsApi, type EntityMeta, type FieldMeta } from '@s4/runtime';
import { besides, fieldOf, filterOf, findable, shown, stateOf, valueChoices, wireType, yesNoKey, type PanelField } from '../../web/src/blocks/filter-panel/logic.ts';
import { bundleFor } from './helpers.ts';

const field = (name: string, type: string, x: Partial<FieldMeta> = {}): FieldMeta => ({ name, type, nullable: true, required: false, label: name, rules: {}, options: [], ...x });
const meta: EntityMeta = {
  entity: 'learner', label: 'Learner', states: [{ value: 'active', label: 'Active' }], status_field: 'status', commands: {},
  fields: [field('city', 'text'), field('level', 'text', { options: [{ value: 'high', label: 'High school' }] }), field('status', 'text'), field('group_id', 'uuid', { ref: 'cohort' }), field('born', 'date'), field('flag', 'bool')],
  list: { search: [], filter: [], sort: [], operators: { city: ['eq', 'in', 'contains'], level: ['eq', 'in'], status: ['eq', 'in'], group_id: ['eq', 'in'], born: ['range'], flag: ['eq'] } },
};
const CITY: PanelField = { field: 'city', kind: 'values' };
const GROUP: PanelField = { field: 'group_id', kind: 'values' };
const typeOf = (n: string) => wireType(fieldOf(meta, n));

test('VALUES: the chosen ones are sent as one of them, and read back', () => {
  assert.ok(shown(CITY, meta) && shown(GROUP, meta));
  assert.equal(shown({ field: 'born', kind: 'values' }, meta), null);
  assert.equal(shown({ field: 'flag', kind: 'values' }, meta), null);
  const f = filterOf([CITY], { city: { values: ['Lyon', 'Lille'] } }, typeOf);
  assert.deepEqual(f, { field: 'city', op: 'in', values: ['Lyon', 'Lille'] });
  assert.deepEqual(stateOf([CITY], f), { city: { values: ['Lyon', 'Lille'] } });
  assert.equal(filterOf([CITY], { city: { values: [] } }, typeOf), null);
});

test('VALUES: OF A FIELD THAT HOLDS SEVERAL, a row matches by any of the chosen ones', () => {
  const m: EntityMeta = {
    ...meta,
    fields: [...meta.fields, field('subject_ids', 'json', { ref: 'option_value', rules: { multiple: true } }), field('modes', 'json', { rules: { multiple: true }, options: [{ value: 'remote', label: 'Remote' }] })],
    list: { ...meta.list!, operators: { ...meta.list!.operators, subject_ids: ['contains_any'], modes: ['contains_any'] } },
  };
  for (const name of ['subject_ids', 'modes']) {
    const f: PanelField = { field: name, kind: 'values' };
    assert.ok(shown(f, m), name);
    const sent = filterOf([f], { [name]: { values: ['a', 'b'] } }, (n) => wireType(fieldOf(m, n)));
    assert.deepEqual(sent, { field: name, op: 'contains_any', values: ['a', 'b'] });
    assert.deepEqual(stateOf([f], sent), { [name]: { values: ['a', 'b'] } });
  }
  // the names of a list of references are searched, the choices of a multi-select are not; no other kind takes the list
  assert.deepEqual(['subject_ids', 'modes'].map((n) => findable(fieldOf(m, n)!, m)), [true, false]);
  for (const kind of ['chips', 'ref', 'yes_no', 'text']) assert.equal(shown({ field: 'subject_ids', kind } as PanelField, m), null, kind);
});

test('VALUES: A YES OR NO OVER A LIST OF REFERENCES asks whether it holds any, as over one reference', () => {
  const m: EntityMeta = {
    ...meta,
    fields: [...meta.fields, field('subject_ids', 'json', { ref: 'option_value', rules: { multiple: true } })],
    // `contains` is not served there; were it, a list of records would still take no typed text
    list: { ...meta.list!, operators: { subject_ids: ['contains_any', 'contains', 'is_empty', 'is_not_empty'] } },
  };
  const has: PanelField = { field: 'subject_ids', kind: 'yes_no' };
  assert.ok(shown(has, m));
  assert.equal(shown({ field: 'subject_ids', kind: 'text' }, m), null);
  const typeOf = (n: string) => wireType(fieldOf(m, n));
  for (const [answer, op] of [['true', 'is_not_empty'], ['false', 'is_empty']]) {
    const sent = filterOf([has], { subject_ids: { [yesNoKey(typeOf('subject_ids'))]: answer } }, typeOf);
    assert.deepEqual(sent, { field: 'subject_ids', op });
    assert.deepEqual(stateOf([has], sent), { subject_ids: { present: answer } });
  }
});

test('VALUES: ITS OWN CHOICE DOES NOT NARROW ITS CHOICES, the other fields do', () => {
  const state = { city: { values: ['Lyon'] }, group_id: { values: ['g1'] } };
  assert.equal(besides([CITY, GROUP], state, 'city', typeOf), JSON.stringify({ field: 'group_id', op: 'in', values: ['g1'] }));
  assert.equal(besides([CITY], state, 'city', typeOf), '');
});

test('VALUES: a chosen value the read left out stays, to be taken off; NO ID IS EVER SHOWN', () => {
  const group = fieldOf(meta, 'group_id')!;
  const read = [{ value: 'g1', label: 'Tuesday', count: 4 }];
  assert.deepEqual(valueChoices(group, meta, read, ['g1', 'g2', 'g3'], { g2: 'Thursday' }, 'Chosen earlier', 'Not found'), [
    { value: 'g2', label: 'Thursday', count: null },
    { value: 'g3', label: 'Chosen earlier', count: null },
    { value: 'g1', label: 'Tuesday', count: 4 },
  ]);
  // a closed list and a status are worded by the metadata, a text by itself
  const one = (f: string, value: string) => valueChoices(fieldOf(meta, f)!, meta, [{ value, label: null, count: 1 }], [], {}, '?', 'Not found')[0].label;
  assert.deepEqual([one('level', 'high'), one('status', 'active'), one('city', 'Lyon')], ['High school', 'Active', 'Lyon']);
});

test('VALUES: A RECORD READ WITHOUT A NAME IS NOT CALLED CHOSEN', () => {
  const got = valueChoices(fieldOf(meta, 'group_id')!, meta, [{ value: 'g9', label: null, count: 1 }], [], {}, 'Chosen earlier', 'Not found');
  assert.deepEqual(got, [{ value: 'g9', label: 'Not found', count: 1 }]);
});

test('VALUES: a looked-up text is offered; a looked-up closed list by its words, and not searched', () => {
  const looked = (name: string, options?: { value: string; label: string }[]) => ({ name, kind: 'lookup', type: 'text', label: name, options });
  const m: EntityMeta = { ...meta, read_model: [looked('site_city', []), looked('mode', [{ value: 'remote', label: 'At a distance' }])], list: { ...meta.list!, operators: { site_city: ['eq', 'in'], mode: ['eq', 'in'] } } };
  assert.ok(shown({ field: 'site_city', kind: 'values' }, m));
  assert.equal(findable(fieldOf(m, 'site_city')!, m), true);
  const mode = fieldOf(m, 'mode')!;
  assert.equal(findable(mode, m), false);
  assert.equal(valueChoices(mode, m, [{ value: 'remote', label: null, count: 2 }], [], {}, '?', '?')[0].label, 'At a distance');
});

test('VALUES: a closed list has no search, which the server refuses on it', () => {
  assert.deepEqual(['city', 'group_id', 'level', 'status'].map((f) => findable(fieldOf(meta, f)!, meta)), [true, true, false, false]);
});

const T = { tenant: 't', commands: [], queries: { 'q.l': { entity: 'learner', kind: 'list' as const, fields: ['id'], args: { filter: '{"field":"status","op":"eq","value":"active"}', limit: '20', sort: 'city' } }, 'q.n': { entity: 'learner', kind: 'count' as const, fields: ['count'] } }, cedar: { roles: { m: { attributes: {}, queries: ['q.l', 'q.n'], commands: [] } } } };
/** Runs `f` with the server answering `answers` in turn (the last one again); returns every address asked. */
async function asked(answers: [number, unknown][], f: (api: any) => Promise<void>, roles = ['m']) {
  const urls: URL[] = [];
  const was = globalThis.fetch;
  globalThis.fetch = (async (u: string) => {
    const [status, body] = answers[Math.min(urls.length, answers.length - 1)];
    urls.push(new URL(u));
    return new Response(JSON.stringify(body), { status });
  }) as typeof fetch;
  try {
    await f(createRecordsApi(T as any, roles, 'http://api.test', 'tok', { valuesWaitMs: 1 }));
  } finally {
    globalThis.fetch = was;
  }
  return urls;
}
const OK: [number, unknown] = [200, { values: [{ value: 'Lyon', label: null, count: 3 }], more: true }];

test("VALUES: THE LIST'S OWN FILTER HOLDS, the filter beside it is added, and the search and page are the widget's", async () => {
  const beside = '{"field":"level","op":"in","values":["high"]}';
  const [u] = await asked([OK], async (api) => assert.deepEqual(await api.valuesInUse('q.l', 'city', { filter: beside }, { find: 'ly', offset: 20 }), { ok: true, items: [{ value: 'Lyon', label: null, count: 3 }], more: true }));
  assert.equal(u.pathname, '/v1/records/learner/values');
  assert.deepEqual(JSON.parse(u.searchParams.get('filter')!), { and: [JSON.parse(T.queries['q.l'].args.filter), JSON.parse(beside)] });
  assert.deepEqual(['field', 'find', 'offset', 'limit', 'sort'].map((k) => u.searchParams.get(k)), ['city', 'ly', '20', null, null]);
});

test('VALUES: A BUSY SERVER IS ASKED AGAIN, three times at most; any other refusal is said at once', async () => {
  const busy: [number, unknown] = [503, { code: 'filters.busy' }];
  const twice = await asked([busy, busy, OK], async (api) => assert.equal((await api.valuesInUse('q.l', 'city', {})).ok, true));
  assert.equal(twice.length, 3);
  const never = await asked([busy], async (api) => assert.equal((await api.valuesInUse('q.l', 'city', {})).error.code, 'filters.busy'));
  assert.equal(never.length, 4);
  const slow = await asked([[503, { code: 'filter.values_too_slow' }]], async (api) => assert.equal((await api.valuesInUse('q.l', 'city', {})).error.code, 'filter.values_too_slow'));
  assert.equal(slow.length, 1);
});

test('VALUES: nothing is asked for a query the reader may not run, nor for one that is no list', async () => {
  const none = await asked([OK], async (api) => assert.equal((await api.valuesInUse('q.l', 'city', {})).ok, false), ['other']);
  const count = await asked([OK], async (api) => assert.equal((await api.valuesInUse('q.n', 'city', {})).ok, false));
  assert.equal(none.length + count.length, 0);
});

test('VALUES: the schema takes no query on it', () => {
  const ok = (fl: unknown) => BLOCK_PROPS['filter-panel@1'].safeParse({ targets: ['list'], fields: [fl] }).success;
  assert.ok(ok(CITY));
  assert.ok(!ok({ ...GROUP, query: 'q.cohorts.list' }));
});

test('VALUES: THE COMPILER REFUSES A FIELD WHOSE VALUES THE SERVER DOES NOT LIST', () => {
  const errors = (fl: any) =>
    bundleFor('oakridge-tutoring', (f: any) => f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], fields: [fl] } })).errors;
  assert.deepEqual(errors({ field: 'group_id', kind: 'values' }), []);
  assert.deepEqual(errors({ field: 'level', kind: 'values' }), []);
  assert.ok(errors({ field: 'birth_date', kind: 'values' }).some((e) => e.code === 'ui.filter.values_not_listed' && e.params.field === 'birth_date'));
});

test('VALUES: A FIELD THAT HOLDS SEVERAL IS TAKEN, a list of anything else is not', () => {
  const errors = (name: string) =>
    bundleFor('oakridge-tutoring', (f: any) => {
      f.tenant.queries['q.people.list'] = { entity: 'individual', kind: 'list', fields: ['id', 'last_name'] };
      f.pages['page.learners'].layout.children.unshift(
        { type: 'block', id: 'people-panel', block: 'filter-panel@1', props: { targets: ['people'], fields: [{ field: name, kind: 'values' }] } },
        { type: 'block', id: 'people', block: 'table@2', props: { query: 'q.people.list', columns: ['last_name'] } },
      );
    }).errors.filter((e) => JSON.stringify(e.params).includes('people-panel'));
  assert.deepEqual(errors('subject_ids'), []);
  assert.deepEqual(errors('modes'), []);
  assert.ok(errors('created_at').some((e) => e.code === 'ui.filter.values_not_listed'));
});

test('VALUES: THE COMPILER TAKES A YES OR NO over a reference or a list of them, not over a list of choices', () => {
  const codes = (name: string) =>
    bundleFor('oakridge-tutoring', (f: any) => {
      f.tenant.queries['q.people.list'] = { entity: 'individual', kind: 'list', fields: ['id', 'last_name'] };
      f.pages['page.learners'].layout.children.unshift(
        { type: 'block', id: 'people-panel', block: 'filter-panel@1', props: { targets: ['people'], fields: [{ field: name, kind: 'yes_no' }] } },
        { type: 'block', id: 'people', block: 'table@2', props: { query: 'q.people.list', columns: ['last_name'] } },
      );
    }).errors.filter((e) => JSON.stringify(e.params).includes('people-panel')).map((e) => e.code);
  assert.deepEqual(codes('site_id'), []);
  assert.deepEqual(codes('subject_ids'), []);
  assert.deepEqual(codes('modes'), ['ui.filter.bad_operator']);
});
