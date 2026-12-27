// G-PCW-57: a bulk action asks a reference whose list depends on a field of each row (`picker.rows: every`). The picker
// offers what fits every picked row; the server still judges each item. Without `rows: every` the compiler refuses it
// (k-bulk-picker-r2).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { everyFilter, lackedBy, pickerArgs, type Source } from '../../web/src/blocks/picker/logic.ts';
import { pickerHint } from '../../web/src/blocks/picker/hint.ts';
import { askedValues, dependentsOf, readPicked } from '../../web/src/blocks/bulk-bar/logic.ts';
import { bundleFor } from './helpers.ts';

const target: any = { status_field: 'status', list: { operators: { person_kinds: ['contains_any'], modes: ['contains_any'] } } };
// an exit reason: offered to the kinds it names (or to all when it names none), and to the modes it names
const src: Source = {
  where: { kind: 'exit_reason' },
  live: ['active'],
  depends: [
    { on: 'kind', match: 'person_kinds', or_empty: true },
    { on: 'modes', match: 'modes', or_empty: true, when_empty: 'any' },
  ],
};
const filterOf = (a: Record<string, string> | null) => (a?.filter ? JSON.parse(a.filter) : undefined);
const fits = (match: string, values: string[]) => ({ or: [{ field: match, op: 'contains_any', values }, { field: match, op: 'is_empty' }] });
const fixed = [{ field: 'kind', op: 'eq', value: 'exit_reason' }, { field: 'status', op: 'in', values: ['active'] }];

test('G-PCW-57: rows alike ask what one of them would', () => {
  const one = { kind: 'tutor', modes: ['remote'] };
  assert.deepEqual(filterOf(pickerArgs(src, {}, target, '', [one, { ...one }])), filterOf(pickerArgs(src, one, target, '')), 'ROWS ALIKE: NOT THE LIST OF ONE OF THEM');
});

test('G-PCW-57: rows that differ ask what fits each of them, every one', () => {
  const f = filterOf(pickerArgs(src, {}, target, '', [{ kind: 'tutor', modes: ['remote'] }, { kind: 'learner', modes: [] }]));
  // the tutor's list and the learner's (no modes: any mode), both, in one flat `and`
  assert.deepEqual(f, { and: [...fixed, fits('person_kinds', ['tutor']), fits('modes', ['remote']), fits('person_kinds', ['learner'])] }, 'ROWS THAT DIFFER: NOT WHAT FITS EVERY PICKED ROW');
});

// the kernel's defaults: records.filter_max_terms 20, records.filter_max_depth 3 groups (packs/core/config-registry.yaml,
// crates/kernel/src/filter.rs `walk`); `depth` counts the groups
const terms = (f: any): number => (f && typeof f === 'object' ? ('and' in f ? f.and.map(terms).reduce((a: number, b: number) => a + b, 0) : 'or' in f ? f.or.map(terms).reduce((a: number, b: number) => a + b, 0) : 1) : 0);
const depth = (f: any): number => (f && typeof f === 'object' && ('and' in f || 'or' in f) ? 1 + Math.max(...(f.and ?? f.or).map(depth)) : 0);
test('G-PCW-57: rows that differ stay under the kernel\'s filter bounds: each term once, one level of `and`', () => {
  const rows = [{ kind: 'tutor', modes: ['remote'] }, { kind: 'learner', modes: ['onsite'] }, { kind: 'tutor', modes: ['onsite'] }, { kind: 'learner', modes: ['remote'] }];
  const f = filterOf(pickerArgs(src, {}, target, '', rows));
  assert.ok(terms(f) <= 20, `TERMS REPEATED PER ROW: ${terms(f)} terms`);
  const searched = filterOf(pickerArgs({ ...src, search: { fields: ['label', 'code'] } }, {}, target, 'ab', rows));
  // the query's own filter may wrap the picker's in one more group
  assert.ok(depth(searched) <= 2, `A NESTED FILTER PER ROW: depth ${depth(searched)}`);
});

test('G-PCW-57: no row read offers nothing, never the whole list', () => {
  assert.equal(pickerArgs(src, {}, target, '', []), null, 'NO ROW: THE LIST UNFILTERED');
});

test("G-PCW-57: the action's fixed values win over a row's; a row without a needed parent offers nothing", () => {
  const f = everyFilter(src, { kind: 'tutor' }, [{ kind: 'learner', modes: ['remote'] }], target);
  assert.deepEqual(f, { and: [...fixed, fits('person_kinds', ['tutor']), fits('modes', ['remote'])] }, 'A FIXED VALUE: NOT THE ACTION\'S');
  const s: Source = { ...src, depends: [{ on: 'kind', match: 'person_kinds' }] };
  assert.equal(pickerArgs(s, {}, target, '', [{ kind: 'tutor' }, { kind: '' }]), null, 'A ROW WITHOUT ITS PARENT: SOMETHING IS OFFERED');
  assert.deepEqual(lackedBy(s, {}, [{ kind: 'tutor' }, { kind: '' }]), ['kind']);
  assert.deepEqual(lackedBy(src, {}, [{ kind: 'tutor', modes: [] }]), [], 'when_empty: any is never lacking');
});

const T = 'oakridge-tutoring';
const REASONS = 'q.kresp.reasons';
const PICKED = { field: 'reason_id', required: true, picker: { query: REASONS } };
const codes = (ask: Record<string, unknown>[]) =>
  bundleFor(T, (f: any) => {
    f.tenant.queries[REASONS] = { entity: 'option_value', kind: 'list', fields: ['id', 'label'] };
    f.cedar.roles.coordinator.queries.push(REASONS);
    f.pages['page.sessions'].layout.children.unshift({ type: 'block', id: 'bulk', block: 'bulk-bar@1', props: { targets: ['list'], actions: [{ command: 'occurrence.cancel', ask }] } });
  }).errors.map((e) => `${e.code}:${e.params.field ?? ''}`);

test('G-PCW-57: a list that depends on each row compiles with rows: every, and only with it', () => {
  // the cancel reason's list depends on each session's delivery mode, which cancel does not fix
  assert.ok(codes([PICKED]).includes('ui.bulk.ref_depends_on_row:reason_id'), 'WITHOUT ROWS: EVERY, A LIST BY ROW COMPILES');
  assert.deepEqual(codes([{ ...PICKED, picker: { query: REASONS, rows: 'every' } }]), [], 'WITH ROWS: EVERY, A LIST BY ROW IS REFUSED');
});

const ctx: any = { s: (_k: string, d: string) => d };
test('G-PCW-57: the hint names a lacking parent by its label, and says when nothing fits every row', () => {
  const s: Source = { ...src, depends: [{ on: 'kind', match: 'person_kinds', map: { tutor: ['pro'] } }] };
  const meta: any = { fields: [{ name: 'kind', label: 'Kind' }] };
  assert.equal(pickerHint({ source: s }, meta, {}, '', ctx, [{ kind: '' }])?.text, 'Some picked rows have no Kind');
  assert.equal(pickerHint({ source: s }, meta, {}, '', ctx, [{ kind: 'tutor' }, { kind: 'learner' }])?.text, 'Nothing fits every picked row', 'A ROW ITS MAP NAMES NOT: NO REASON GIVEN');
});

test('G-PCW-57: a value asked in the form wins over each row\'s and takes back what depends on it; an empty one does not', () => {
  assert.deepEqual(askedValues({ detail: 'x' }, { kind: 'tutor', modes: [], note: '' }), { detail: 'x', kind: 'tutor' }, 'AN EMPTY ANSWER HIDES THE ROWS\' VALUES');
  const asked = [{ field: 'kind' }, { field: 'exit_reason_id', m: { source: src } }];
  assert.deepEqual(dependentsOf(asked, 'kind'), ['exit_reason_id'], 'A NEW PARENT KEEPS A CHOICE MADE UNDER THE OLD ONE');
  assert.deepEqual(dependentsOf(asked, 'note'), []);
});

/** A table's query, served `page` rows at most, of `have`. */
const table = (have: string[], page: number, log: unknown[] = []) => async (a: Record<string, string>) => {
  log.push(a);
  const want: string[] = JSON.parse(a.filter).values;
  const rows = have.filter((id) => want.includes(id)).map((id) => ({ id, kind: 'tutor' }));
  return { rows: rows.slice(Number(a.offset ?? 0), Number(a.offset ?? 0) + Math.min(page, Number(a.limit))) };
};
test('G-PCW-57: the picked rows are read by pages until each one is in, or nothing is offered', async () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];
  const log: any[] = [];
  const r: any = await readPicked(table(ids, 2, log), ids, 3);
  assert.deepEqual(r.rows?.map((x: any) => x.id), ids, 'A SHORT PAGE TAKEN FOR THE WHOLE READ');
  assert.ok(log.every((a) => JSON.parse(a.filter).values.length <= 3), 'MORE IDS IN A READ THAN ASKED');
  assert.deepEqual((await readPicked(table(['a', 'b'], 9), ['a', 'b', 'c'])) as any, { error: { code: 'bulk.rows_unread' } }, 'A ROW NOT READ: THE OTHERS\' LIST OFFERED');
  assert.deepEqual((await readPicked(async () => ({ rows: [], error: { code: 'access.query_denied' } }), ['a'])) as any, { error: { code: 'access.query_denied' } }, 'A REFUSED READ: NOT SAID');
  assert.deepEqual((await readPicked(async () => { throw new Error('offline'); }, ['a'])) as any, { error: { code: 'internal.error' } }, 'A FAILED READ: WAITS FOR EVER');
});
